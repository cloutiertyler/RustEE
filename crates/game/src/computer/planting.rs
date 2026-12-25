//! A computer player's citizen that looks for somewhere to unload plants a Settlement instead
//! when its resource lies too far from every drop site (`PlantSettlementForCitizen` 0048b367,
//! called first by the gather goal's FindStorage and FindNewStorage entry, `EnterFindStorage`
//! 0060fdca; `notes/computer_players.md` 3.2.4), read in the decompilation and disassembly.
//!
//! With `d` the drop-off distance (`+0xe10`), in order:
//!
//! 1. the Build toggle (`+0xefc`), the resource manager's activity 1 (`+0x188`), and a
//!    Settlement the player can build with a Citizen and pay for (`FUN_00555710(0x2b, 0x20)`);
//! 2. a resource, whose distance from the goal's storage, when it has one, is over `d`;
//! 3. no unfinished Settlement with hit points, whoever owns it, around the citizen's tile
//!    within twice its sight (`FUN_00610d72`);
//! 4. the nearest drop site (`FindDropSite(unit, 1)` 005ff597) missing, farther than `d` from
//!    the resource or, for a citizen (unit class 6), on another land than the citizen;
//! 5. no Settlement waiting in the build queues (`FUN_00465640(0x2b)`);
//! 6. wood needs a forest of at least five tiles at its tile (`FUN_0042c4d5`), and a herd
//!    animal (family 0x11) is never settled at;
//! 7. the spot: for wood, rings 2 to 9 around the citizen's tile, the first tile on the
//!    citizen's land whose footprint can be placed (`FindQuarrySpot` 005fed5a); for anything
//!    else the Settlement spot of the first center that lists the resource (`FUN_0043143d`,
//!    `FindBuildingSpot`'s case 43, `computer::civic_spots`), no center giving none;
//! 8. the spot within `d` of the resource's tile, and no Settlement, Town Center or Capitol of
//!    the player's within `0.75 d` of it (`CheckPlannedSettlementsNear` 0046528a).
//!
//! Then the foundation is laid (`CreateBuildingFoundation` 0062ef8a), a build goal on it goes in
//! front of the gather goal, and the citizen makes for it (MoveToRepairSite). The distances of
//! steps 2 and 4 are unrounded on the x87 stack (`DistanceToUnit` 00489d06), compared with the
//! whole `d²`. No random draws.
//!
//! The computer player's tables come from the kit it lent the world (`computer::kill_answer`).
//! A citizen that gets here while its own player thinks, whose state is then held apart from the
//! world, does not plant **[port]**: nothing a think orders enters FindStorage at once.

use super::centers::{object_tile, squared};
use super::{Computer, Computers};
use crate::behavior::{Goal, Target};
use crate::garrison::{CAPITOL, SETTLEMENT, TOWN_CENTER};
use crate::scalar::X87;
use crate::units::{CITIZEN_CLASS, Unit};
use crate::world::World;

/// The wood resource (`+0x38` 3), and the fewest tiles of its forest (`+0x1c`).
const WOOD: i32 = 3;
const FOREST_TILES_MIN: u32 = 5;
/// The herd animals' family (`class+0x4c4`).
const HERD_FAMILY: i32 = 0x11;
/// The rings `FindQuarrySpot` walks.
const QUARRY_RINGS: core::ops::Range<u32> = 2..10;
/// The keep-out of the player's towns, as a share of the drop-off distance (`DAT_008257b0`).
const TOWN_SHARE: f32 = 0.75;
/// The widest search `units_around_point` takes (port-only bound: a sight of 16 doubled).
const SEARCH_MAX: f32 = 32.0;

impl World<'_> {
    /// `PlantSettlementForCitizen` (0048b367) for gatherer `index`, which has just entered
    /// FindStorage or FindNewStorage under its gather goal. Whether it planted: its build goal
    /// then heads its goals, and it is to enter MoveToRepairSite.
    pub(crate) fn plant_settlement(&mut self, index: u32) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let owner = usize::from(unit.owner);
        if self.computer_state.players[owner].is_none() {
            return false;
        }
        let Some(kit) = self.answer_kit else { return false };
        let mut computers = kit.computers();
        computers.load_player(self, unit.owner);
        let Some(spot) = computers.planting_spot(unit.owner, self, index) else { return false };
        let tech = super::build::tech_of(self, SETTLEMENT).copied().expect("it can be built");
        let Some(site) = self.lay_foundation(unit.owner, (SETTLEMENT, &tech), spot) else {
            return false;
        };
        let target = self.build_target(site);
        self.push_goal(index, Goal { target, player: false, attempts: 0 }, true);
        let after = self.units()[crate::map::index(index)];
        assert!(matches!(after.goal.target, Target::Build { .. }), "the site comes first");
        assert!(!after.queued.is_empty(), "the gathering waits behind it");
        true
    }

    /// `FUN_00610d72`: whether an unfinished Settlement with hit points, anyone's, stands
    /// around `unit`'s tile within twice its sight.
    fn settlement_rising_near(&self, unit: &Unit) -> bool {
        let sight = self.kind(unit.owner, unit.class).line_of_sight;
        let (x, y) = object_tile(self, unit);
        #[allow(clippy::cast_precision_loss, reason = "a tile, as the original's fild")]
        let point = (x as f32, y as f32);
        let mut found = [0u32; crate::regions::FOUND_MAX];
        let count = self.units_around_point(point, (sight + sight).min(SEARCH_MAX), &mut found);
        let rising = found[..count].iter().any(|at| {
            let other = &self.units()[crate::map::index(*at)];
            other.class == SETTLEMENT && other.hit_points > 0 && other.foundation
        });
        assert!(sight >= 0.0, "a sight");
        assert!(count <= found.len(), "a bounded search");
        rising
    }
}

impl Computers<'_> {
    /// Steps 1 to 8 (see the module's notes) for gatherer `index`: the tile its Settlement goes
    /// to, if it is to plant one. The drop-site search may drop its load, as the original's.
    fn planting_spot(&self, player: u8, world: &mut World<'_>, index: u32) -> Option<(u16, u16)> {
        // Read where it stands: every gatherer looking for a drop site asks, and a copy of the
        // whole state for each would be long.
        let state = |world: &World<'_>, asked: &dyn Fn(&Computer) -> bool| {
            world.computer_state.players[usize::from(player)].as_ref().is_some_and(asked)
        };
        let unit = world.units()[crate::map::index(index)];
        if !world.ai_toggle(player, crate::world::AI_BUILD)
            || !state(world, &|c| Self::on(c, 1))
            || !Self::can_build(world, player, SETTLEMENT)
        {
            return None;
        }
        let Target::Gather { resource, storage, .. } = unit.goal.target else { return None };
        let resource = world.unit(resource?).copied()?;
        // One rebuilt this tick is still the dead unit it was, near enough all the same
        // (0048b435 asks only that the goal has one).
        let storage = storage.and_then(|s| world.unit_or_replaced(s));
        let distance = self.drop_distance();
        let reach = X87::load_double(f64::from(distance * distance));
        if storage.is_some_and(|s| reach >= world.distance_to_unit(&s, &resource)) {
            return None;
        }
        if world.settlement_rising_near(&unit) {
            return None;
        }
        if let Some(at) = world.find_drop_site(index, true) {
            let drop = world.units()[crate::map::index(at)];
            let near = reach >= world.distance_to_unit(&drop, &resource);
            let citizen = world.class_of(&unit).unit_class == CITIZEN_CLASS;
            if near && (!citizen || land_of(world, &drop) == land_of(world, &unit)) {
                return None;
            }
        }
        if state(world, &|c| Self::building_queued(c, SETTLEMENT)) {
            return None;
        }
        let computer = world.computer_state.players[usize::from(player)].as_ref()?;
        let spot = self.spot_for(computer, world, (&unit, &resource))?;
        let corner = (i32::from(spot.0), i32::from(spot.1));
        let far = squared(corner, object_tile(world, &resource));
        if far > i64::from(distance * distance) {
            return None;
        }
        #[allow(clippy::cast_precision_loss, reason = "a few tiles")]
        let keep = (X87::load(distance as f32) * TOWN_SHARE).store();
        let keep = (X87::load(keep) * keep).store();
        let tile = (u32::from(spot.0), u32::from(spot.1));
        let crowded = [SETTLEMENT, TOWN_CENTER, CAPITOL]
            .iter()
            .any(|town| super::spots::any_within(world, (player, *town), tile, keep));
        assert!(keep >= 0.0, "a squared distance");
        assert!(player != 0, "the world plants nothing");
        (!crowded).then_some(spot)
    }

    /// Steps 6 and 7: what the resource asks, and the spot.
    fn spot_for(
        &self,
        computer: &Computer,
        world: &World<'_>,
        (unit, resource): (&Unit, &Unit),
    ) -> Option<(u16, u16)> {
        let class = world.class_of(resource);
        let (kind, family) = (world.resource_type_of(resource), class.family);
        if kind == WOOD {
            let (x, y) = object_tile(world, resource);
            let tile = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
            let forest = world.forest_at(tile).and_then(|id| world.forests().get(id));
            if forest.is_none_or(|f| f.tiles < FOREST_TILES_MIN) {
                return None;
            }
        }
        if family == HERD_FAMILY {
            return None;
        }
        if kind == WOOD {
            return quarry_spot(world, unit);
        }
        let centers = &world.centers[usize::from(computer.player)];
        let at = centers.list().iter().position(|c| c.contains(resource.id))?;
        assert!(resource.amount > 0 || !resource.alive, "a resource");
        assert!(at < usize::from(centers.count), "a center of the player's");
        self.settlement_spot(computer, world, at)
    }
}

/// `FindQuarrySpot` (005fed5a) for a Settlement: rings 2 to 9 around `unit`'s tile, the first
/// tile on its land body where the footprint can be placed by its player.
fn quarry_spot(world: &World<'_>, unit: &Unit) -> Option<(u16, u16)> {
    let size = world.rules.classes.get(usize::from(SETTLEMENT))?.tile_size.clamp(1, 16);
    let centre = unit.tile();
    let land = super::build::land_body(world, centre);
    let mut tiles = [(0u32, 0u32); 8 * QUARRY_RINGS.end as usize];
    for ring in QUARRY_RINGS {
        let count = super::spots::ring_tiles(world, centre, ring, &mut tiles);
        let key = (unit.owner, SETTLEMENT);
        let found = tiles[..count].iter().find(|t| {
            super::build::land_body(world, **t) == land
                && super::tower_sites::rect_placeable(world, key, **t, size)
        });
        if let Some((x, y)) = found {
            return Some((u16::try_from(*x).ok()?, u16::try_from(*y).ok()?));
        }
    }
    assert!(size >= 1, "a footprint");
    assert!(centre.0 < world.map().side(), "a citizen on the map");
    None
}

/// The land or water `unit`'s tile lies on (`GetUnitTileAreaId` 0041e111).
fn land_of(world: &World<'_>, unit: &Unit) -> u16 {
    let (x, y) = object_tile(world, unit);
    let tile = (u32::try_from(x).expect("on the map"), u32::try_from(y).expect("on the map"));
    assert!(tile.0 < 1024 && tile.1 < 1024, "a corner near the map");
    world.area_at(tile)
}

#[cfg(test)]
#[allow(clippy::cast_possible_wrap, clippy::cast_precision_loss, reason = "small test tiles")]
mod tests {
    use super::super::centers::{Center, Centers};
    use super::super::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::behavior::{Goal, Mode, Target};
    use crate::classes::Class;
    use crate::world::World;
    use crate::world::tests::Fixture;

    const TREE: u16 = 3;
    const HALL: u16 = 4;
    const MINE: u16 = 5;

    /// A 64-tile world where a Settlement (43, two tiles, 10 wood) can be built by a Citizen
    /// (class 2) and the hall (4) is a drop site for anything.
    fn fixture() -> Fixture {
        let mut fixture = Fixture::sized(32);
        (fixture.classes[2].unit_class, fixture.classes[4].unit_class) = (6, 2);
        fixture.classes.resize(44, Class::default());
        let (tree, hall) = (fixture.classes[3], fixture.classes[4]);
        fixture.classes[5] = Class { resource_type: 5, resource_amount: 100, ..tree };
        fixture.classes[43] = Class { tech_id: 9300, tile_size: 2, hit_points: 100, ..hall };
        fixture.techs.push(crate::techs::Tech {
            id: 9300,
            costs: [0, 0, 0, 10, 0, 0, 0],
            build_milliseconds: 1000,
            object: 43,
            producers: [2, 0, 0, 0],
            producer_count: 1,
            ..crate::techs::Tech::default()
        });
        fixture
    }

    /// Player 1's computer player at (20, 32), its activity 1 on, and its citizen at `citizen`
    /// about to unload a load from `resource`.
    fn ask(world: &mut World<'_>, citizen: u32, resource: u32, storage: Option<u32>) -> bool {
        let index = world.index_of(citizen).unwrap();
        let target = Target::Gather { resource: Some(resource), storage, mode: Mode::Resource };
        world.clear_goals(index);
        world.unit_mut(index).goal = Goal { target, player: false, attempts: 0 };
        world.plant_settlement(index)
    }

    /// Each refusal in turn, then the plant: the Build toggle; the goal's storage within the
    /// drop-off distance (6); an unfinished Settlement, even an enemy's, in the citizen's doubled
    /// sight; a drop site within the distance; no center listing the mine; and with all clear
    /// the center's Settlement spot, the build goal before the gathering, the price paid. Two
    /// runs are alike.
    #[test]
    fn a_far_mine_gets_a_settlement() {
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[14].first = 36;
        let roster = Roster { citizen: 2, town_center: HALL, ..Roster::default() };
        for storage in [false, true] {
            let mut fixture = fixture();
            fixture.players = 3;
            let mut world = fixture.world(5);
            let hall = world.spawn(1, HALL, 20.5, 32.5, None).unwrap();
            let citizen = world.spawn(1, 2, 44.5, 32.5, None).unwrap();
            let near = world.spawn(0, MINE, 24.5, 32.5, None).unwrap();
            let far = world.spawn(0, MINE, 46.5, 32.5, None).unwrap();
            world.set_stockpile(1, [0, 0, 0, 25, 0, 0, 0]);
            assert!(!ask(&mut world, citizen, far, None), "no computer player yet");
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
            computers.start(&mut world);
            computers.lend(&mut world);
            let mut computer = computers.computer(&world, 1);
            computer.activities = 0;
            world.computer_state.players[1] = Some(computer);
            let mut centers = Centers::default();
            assert!(centers.push(Center::founded(near, 5)));
            assert!(centers.push(Center::founded(far, 5)));
            world.centers[1] = centers;
            assert!(!ask(&mut world, citizen, far, None), "activity 1 off");
            computer.activities = 1 << 1;
            world.computer_state.players[1] = Some(computer);
            let kept = storage.then_some(hall);
            assert!(!ask(&mut world, citizen, near, kept), "the hall is 4 tiles off");
            let rising = world.spawn(2, 43, 41.0, 37.0, None).unwrap();
            let at = world.index_of(rising).unwrap();
            world.unit_mut(at).foundation = true;
            assert!(!ask(&mut world, citizen, far, kept), "one is rising in sight");
            world.unit_mut(at).foundation = false;
            world.centers[1] = Centers::default();
            assert!(!ask(&mut world, citizen, far, kept), "no center lists the mine");
            world.centers[1] = centers;
            assert!(ask(&mut world, citizen, far, kept), "planted");
            let site = *world.units().iter().find(|u| u.class == 43 && u.owner == 1).unwrap();
            assert!(site.foundation && site.hit_points == 1, "a foundation");
            let (x, y) = (site.tile().0 as i32, site.tile().1 as i32);
            assert!((x - 46).pow(2) + (y - 32).pow(2) <= 72, "by the mine: {:?}", (x, y));
            assert_eq!(world.player(1).unwrap().stockpile[3], 15, "paid");
            let unit = *world.unit(citizen).unwrap();
            assert_eq!(unit.goal.target, world.build_target(site.id), "to build first");
            assert_eq!(unit.queued.len(), 1, "then to gather on");
            assert!(!ask(&mut world, citizen, far, kept), "its own rises now");
        }
    }

    /// A Settlement that fills up and becomes a Town Center in the tick its gatherer looks for
    /// another storage plants no new one: the goal still points at the old, dead unit where it
    /// stood, within the drop-off distance (0048b435 to 0048b450 ask nothing else of it). The
    /// new one is on its owner's list only from the tick's end (0055f8bb), so until then the
    /// drop site found is the next one, however far (NeoEE, mixed game 5007, tick 4148).
    #[test]
    fn a_storage_rebuilt_this_tick_is_still_near() {
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[14].first = 36;
        let roster = Roster { citizen: 2, town_center: HALL, ..Roster::default() };
        let mut fixture = fixture();
        fixture.classes.push(fixture.classes[usize::from(HALL)]);
        let mut world = fixture.world(5);
        let hall = world.spawn(1, HALL, 20.5, 32.5, None).unwrap();
        let other = world.spawn(1, HALL, 40.5, 32.5, None).unwrap();
        let citizen = world.spawn(1, 2, 22.5, 32.5, None).unwrap();
        let mine = world.spawn(0, MINE, 24.5, 32.5, None).unwrap();
        world.set_stockpile(1, [0, 0, 0, 25, 0, 0, 0]);
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        computers.lend(&mut world);
        let mut computer = computers.computer(&world, 1);
        computer.activities = 1 << 1;
        world.computer_state.players[1] = Some(computer);
        let mut centers = Centers::default();
        assert!(centers.push(Center::founded(mine, 5)));
        world.centers[1] = centers;
        let (index, host) = (world.index_of(citizen).unwrap(), world.index_of(hall).unwrap());
        let far = world.index_of(other);
        assert_eq!(world.find_drop_site(index, true), Some(host), "the near one");
        world.added.ticking = true;
        world.upgrade_garrison(host, 44);
        assert!(world.unit(hall).is_none(), "another unit stands there");
        assert_eq!(world.find_drop_site(index, true), far, "not listed yet");
        assert!(!ask(&mut world, citizen, mine, Some(hall)), "the old one is near");
        assert!(ask(&mut world, citizen, mine, None), "with none it would plant");
    }

    /// Wood: a forest of four tiles plants nothing; of five, the Settlement goes to ring 2 round
    /// the citizen, whatever the centers list.
    #[test]
    fn a_forest_of_five_tiles_gets_a_settlement() {
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[14].first = 36;
        let roster = Roster { citizen: 2, town_center: HALL, ..Roster::default() };
        for trees in [4usize, 5] {
            let mut fixture = fixture();
            let tree = &mut fixture.classes[usize::from(TREE)];
            (tree.unit_class, tree.blocks, tree.resource_type) = (1, true, 3);
            let mut world = fixture.world(5);
            world.spawn(1, HALL, 10.5, 32.5, None).unwrap();
            let grown: [Option<u32>; 5] = core::array::from_fn(|at| {
                let x = 44.5 + at as f32;
                (at < trees).then(|| world.spawn(0, TREE, x, 32.5, None).unwrap())
            });
            let tree = grown[0].unwrap();
            world.build_sub_sectors();
            let citizen = world.spawn(1, 2, 44.5, 30.5, None).unwrap();
            world.set_stockpile(1, [0, 0, 0, 25, 0, 0, 0]);
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
            computers.start(&mut world);
            computers.lend(&mut world);
            let mut computer = computers.computer(&world, 1);
            computer.activities = 1 << 1;
            world.computer_state.players[1] = Some(computer);
            let planted = ask(&mut world, citizen, tree, None);
            assert_eq!(planted, trees == 5, "{trees} trees");
            let site = world.units().iter().find(|u| u.class == 43).map(|u| u.tile());
            let ring = site.map(|(x, y)| x.abs_diff(44).max(y.abs_diff(30)));
            assert_eq!(site.is_some(), planted, "laid or not");
            assert!(ring.is_none_or(|r| (1..=3).contains(&r)), "ring 2: {site:?}");
        }
    }
}

//! Where a ship and the passengers it is ordered to take meet (`notes/movement.md` 5.2.2): the
//! two tiles of its load goal, the ship's own (`EEUGLoadTransport+0x54`) and the one its
//! passengers walk to (`+0x5c`), as `EEUGLoadTransport::ComputeRendezvousPoint` (00614939)
//! asks the naval transport's class for them (slot 56, `EEUCNavalTransport::GetRendezvousPoint`
//! 006072e3), read from the disassembly.
//!
//! - **One area** (`GetTileAreaId_00412f4c` of the goal's first passenger and of the ship): both
//!   tiles are the ship's own (the base, `EEUCTransport::GetRendezvousPoint` 00608e30).
//! - **Two areas**: the ship's tile is the water tile toward the passenger, nearest the ship
//!   itself (`FUN_00609869(ship, from = its tile, to = the passenger's, target = its tile,
//!   water)`, [`World::passenger_side`]), and the passengers' the shore beside it nearest the
//!   passenger (`PickShoreTileNear_00609523`, [`World::shore_tile_near`], kept at the goal's
//!   zeroed `+0x5c` for a kind it does not handle).
//! - Then, either way, `FindUnloadTile_00608e7f`: a passengers' tile the class may unload at
//!   (slot 61, [`World::transport_unloads_at`]) stays; else the tiles of the square of half
//!   side 2 round it (`ListTilesInSquare_006355cc`, x outer), sorted by squared distance to it
//!   (`FinalInsertionSort_Stride8_0060a3bd`, the library sort, `LessBySquaredDistance_00608d31`),
//!   the first on the map that the class may unload at and no unit blocks
//!   (`GetTileBlockers_00629759`); none, the ship's own tile. The land transport's point
//!   (00605699) goes through it too, as both tiles, falling back on its passenger's tile.
//!
//! The ship's class first asks slot 55 for the passenger nearest it (00608d6b) and drops the
//! answer, so nothing here depends on it. The first passenger is the set's first, its lowest
//! id (`crate::group_load`). A tile off the map (the searches'
//! `−10000`) is not kept: the ship's own tile stands in, where the original's goal would hold the
//! point and its move fail **[port]**.

use crate::units::Unit;
use crate::world::World;

/// The half side of the square `FindUnloadTile_00608e7f` lists round the passengers' tile
/// (`ListTilesInSquare_006355cc(x, y, 2, 1)`, both ends included).
const SQUARE_HALF_SIDE: i32 = 2;
/// The tiles of that square.
const SQUARE_TILES: usize = 25;
/// Its side.
const SQUARE_SIDE: usize = 5;
/// The naval transport's unit class (`class+0x4b4`), whose fallback is its own tile.
const NAVAL_TRANSPORT: i32 = 0x12;

const _: () = assert!(
    SQUARE_SIDE * SQUARE_SIDE == SQUARE_TILES && 2 * SQUARE_HALF_SIDE + 1 == 5,
    "the square's tiles"
);

impl World<'_> {
    /// The load goal's two tiles for ship `host` and its first passenger `index`
    /// (`EEUCNavalTransport::GetRendezvousPoint` 006072e3, then `FindUnloadTile_00608e7f`): the
    /// ship's own and the passengers'.
    pub(crate) fn ship_rendezvous(&self, index: u32, host: u32) -> ((u16, u16), (u16, u16)) {
        let (passenger, transport) =
            (self.units()[crate::map::index(index)], self.units()[crate::map::index(host)]);
        let own_tile = signed(transport.tile());
        let other = signed(passenger.tile());
        let (own, passengers) = if self.record_at(other) == self.record_at(own_tile) {
            (own_tile, own_tile)
        } else {
            let own = self.passenger_side(&transport, (own_tile, other, own_tile, true));
            (own, self.shore_tile_near(&transport, own, other, (0, 0)))
        };
        let passengers = self.find_unload_tile((host, &transport), other, own, passengers);
        let standing = self.kept(own_tile).expect("a ship stands on the map");
        let own_kept = self.kept(own).unwrap_or(standing);
        let passengers_kept = self.kept(passengers).unwrap_or(own_kept);
        assert!(index != host, "a ship does not carry itself");
        assert!(u32::from(own_kept.0) < self.map().side(), "a tile of the map");
        assert!(u32::from(passengers_kept.1) < self.map().side(), "a tile of the map");
        (own_kept, passengers_kept)
    }

    /// The land transport's meeting tile (`EEUCLandTransport::GetRendezvousPoint` 00605699):
    /// its point toward passenger `index`, `tile`, through `FindUnloadTile_00608e7f` as both the
    /// transport's tile and the passengers', which then take the transport's.
    pub(crate) fn land_rendezvous(&self, index: u32, host: u32, tile: (u16, u16)) -> (u16, u16) {
        let (passenger, transport) =
            (self.units()[crate::map::index(index)], self.units()[crate::map::index(host)]);
        let point = (i32::from(tile.0), i32::from(tile.1));
        let found =
            self.find_unload_tile((host, &transport), signed(passenger.tile()), point, point);
        let kept = self.kept(found).unwrap_or(tile);
        assert!(self.class_of(&transport).unit_class != NAVAL_TRANSPORT, "a land transport");
        assert!(u32::from(kept.0) < self.map().side(), "a tile of the map");
        kept
    }

    /// `FindUnloadTile_00608e7f` for `transport` (at `host`), whose goal's first passenger
    /// stands on `first`: the passengers' tile `passengers` when the class unloads there, else
    /// the nearest tile of the square round it it unloads at and nothing blocks, else the
    /// ship's tile `own` (another transport's: the first passenger's tile).
    fn find_unload_tile(
        &self,
        (host, transport): (u32, &Unit),
        first: (i32, i32),
        own: (i32, i32),
        passengers: (i32, i32),
    ) -> (i32, i32) {
        if self.unloads_at_signed(host, passengers) {
            return passengers;
        }
        let mut square = [(0i32, 0i32); SQUARE_TILES];
        let mut count = 0usize;
        for x in passengers.0 - SQUARE_HALF_SIDE..=passengers.0 + SQUARE_HALF_SIDE {
            for y in passengers.1 - SQUARE_HALF_SIDE..=passengers.1 + SQUARE_HALF_SIDE {
                square[count] = (x, y);
                count += 1;
            }
        }
        let squared = |t: &(i32, i32)| {
            let (dx, dy) = (i64::from(t.0 - passengers.0), i64::from(t.1 - passengers.1));
            dx * dx + dy * dy
        };
        crate::stl_sort::sort(&mut square, &|a, b| squared(a) < squared(b));
        let found = square.iter().copied().find(|&tile| {
            self.map_tile(tile).is_some()
                && self.unloads_at_signed(host, tile)
                && !self.blocks(transport, tile)
        });
        let naval = self.class_of(transport).unit_class == NAVAL_TRANSPORT;
        let tile = found.unwrap_or(if naval { own } else { first });
        assert_eq!(count, SQUARE_TILES, "the whole square listed");
        assert!(found.is_none_or(|t| squared(&t) <= 8), "within the square");
        tile
    }

    /// Slot 61 ([`World::transport_unloads_at`]) at signed coordinates: no tile off the map.
    fn unloads_at_signed(&self, host: u32, (x, y): (i32, i32)) -> bool {
        let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else { return false };
        let side = self.map().side();
        let unloads = x < side && y < side && self.transport_unloads_at(host, (x, y));
        assert!(!unloads || x < side, "a tile of the map");
        assert!(!unloads || y < side, "a tile of the map");
        unloads
    }

    /// A tile the goal may hold: on the map, as whole words.
    fn kept(&self, (x, y): (i32, i32)) -> Option<(u16, u16)> {
        self.map_tile((x, y))?;
        let tile = (u16::try_from(x).ok()?, u16::try_from(y).ok()?);
        assert!(u32::from(tile.0) < self.map().side(), "a tile of the map");
        assert!(u32::from(tile.1) < self.map().side(), "a tile of the map");
        Some(tile)
    }
}

/// A tile's coordinates, signed.
fn signed((x, y): (u32, u32)) -> (i32, i32) {
    let tile = (i32::try_from(x).expect("small map"), i32::try_from(y).expect("small map"));
    assert!(tile.0 >= 0 && tile.1 >= 0, "on the map");
    tile
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::behavior::loads::tests::{PASSENGER, storage, table};
    use crate::behavior::unloads::tests::SCRIPT as TRANSPORT;
    use crate::behavior::{Behaviors, Stance, Target};
    use crate::command::{Action, Command};
    use crate::transport::Ferry;
    use crate::world::World;
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// PickedUpLoadableUnits, which a loading transport enters at each waypoint of its way.
    const PICKED_UP_LOADABLE_UNITS: u16 = 12003;

    /// Submits player 1's `action`; a load's passenger is selected, as its sender has it.
    fn order(world: &mut World<'_>, sequence: u32, action: Action) {
        let tick = world.tick();
        if let Action::Load { unit, .. } = action {
            world.order_select(1, unit, true);
        }
        world.submit(Command { tick, player: 1, sequence, action }).unwrap();
    }

    /// A 64-tile map with a sea west of `x = 28` and an island in it (x 18 to 20, y 18 to 26)
    /// between the ship's start and the shore, a scripted ship (class 5: room 4, loads within
    /// 3, unloads within 4) and scripted passengers (class 1); handed to `then`.
    fn with_sea(then: &mut dyn FnMut(&mut World<'_>, u16)) {
        let (mut idle, mut carrier_storage, mut rider_storage) =
            (storage(4), storage(32), storage(32));
        let tables = [
            table(b"", &mut idle),
            table(TRANSPORT, &mut carrier_storage),
            table(PASSENGER, &mut rider_storage),
        ];
        let mut fixture = Fixture::sized(32);
        let mut ship = fixture.classes[1];
        ship.unit_class = crate::transport::KINDS[2];
        (ship.transport_capacity, ship.load_range, ship.unload_range) = (4, 3.0, 4.0);
        (ship.attack, ship.combat_type, ship.hit_points) = (0.0, None, 100);
        ship.passes = [false; crate::map::TILE_CLASS_COUNT];
        ship.passes[usize::from(crate::map::TILE_CLASS_DEEP_WATER)] = true;
        ship.acceleration = 4.0;
        ship.behavior_group = 1;
        fixture.classes.push(ship);
        let ship_class = u16::try_from(fixture.classes.len() - 1).unwrap();
        fixture.classes[1].fits[2] = true;
        fixture.classes[1].passes[usize::from(crate::map::TILE_CLASS_DEEP_WATER)] = false;
        fixture.classes[1].population = 1;
        fixture.classes[1].inner_collision_sphere = 0.5;
        fixture.classes[1].path_obstacle = true;
        fixture.classes[1].behavior_group = 2;
        let stances = [Stance::default()];
        let mut world = fixture.world(3);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        let side = world.map().side();
        for x in 0..28 {
            for y in 0..side {
                let island = (18..=20).contains(&x) && (18..=26).contains(&y);
                if !island {
                    world.map_mut().set_class(x, y, crate::map::TILE_CLASS_DEEP_WATER);
                }
            }
        }
        world.analyze_map();
        // The water bodies stand before the first tick, as in a game.
        world.sub_sectors();
        then(&mut world, ship_class);
    }

    /// Read from 006072e3 and 00608e7f: a ship at (14, 22) ordered to take a passenger standing
    /// 8 tiles inland at (36, 30) (another area) heads for the shore water tile of the
    /// passenger's land nearest the ship itself, (27, 22), and the passenger for the land tile
    /// beside it nearest the passenger, (28, 23), which the ship may unload at. Before, the
    /// port sent the ship to the water nearest the passenger and stopped it for good at the
    /// first waypoint of its way round the island (PickedUpLoadableUnits waited on CanIMove,
    /// 8012, which was not answered); now it sails on, both reach their tiles and the passenger
    /// boards, and the run is the same twice.
    #[test]
    fn a_ship_meets_a_passenger_far_inland_at_the_shore_nearest_it() {
        let mut runs = Vec::new();
        for _ in 0..2 {
            with_sea(&mut |world, ship_class| {
                let ship = world.spawn(1, ship_class, 14.5, 22.5, None).unwrap();
                let rider = world.spawn(1, 1, 36.5, 30.5, None).unwrap();
                let (host, index) = (world.index_of(ship).unwrap(), world.index_of(rider).unwrap());
                assert_eq!(world.ship_rendezvous(index, host), ((27, 22), (28, 23)));
                order(world, 0, Action::Load { unit: rider, transport: ship });
                world.step();
                let carrier = world.units()[host as usize];
                // The goal waits behind an auto waypoint round the island (`crate::routes`).
                let held = if carrier.chain.head(&carrier.goal).is_some() {
                    carrier.chain.order
                } else {
                    carrier.goal
                };
                let Target::Load { x, y, passenger, reach } = held.target else {
                    panic!("a load goal: {:?}", held.target)
                };
                assert_eq!(((x, y), passenger), ((27, 22), (28, 23)), "the load goal's two tiles");
                // `ComputeLoadRange` (006148d4): (3 + 0.5 × 0.5)² = 10.5625, rounded up.
                assert_eq!(reach, 11, "the reach from the set's first passenger");
                let mut seen = Vec::new();
                for _ in 0..1500 {
                    world.step();
                    let action = world.units()[host as usize].action;
                    if !seen.contains(&action) {
                        seen.push(action);
                    }
                    if world.aboard(ship).0 == 1 {
                        break;
                    }
                }
                assert!(seen.contains(&PICKED_UP_LOADABLE_UNITS), "a waypoint met: {seen:?}");
                assert_eq!(world.aboard(ship), (1, 1), "aboard: {seen:?}");
                // It boards where the two meet, the ship within its loading reach (3) of the
                // passengers' tile.
                let carrier = world.units()[host as usize];
                let (dx, dy) = (carrier.x - 28.0, carrier.y - 23.0);
                assert!(dx * dx + dy * dy <= 16.0, "met at ({}, {})", carrier.x, carrier.y);
                assert_eq!(world.unit(rider).unwrap().ferry, Ferry::Carried { transport: ship });
                runs.push(world.checksum());
            });
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
    }

    /// `FindUnloadTile_00608e7f`'s square: with ship and passenger in one area (both on the
    /// sea's tiles, the passenger a unit that may stand there), both tiles start as the ship's,
    /// deep water, where the ship may not unload; the nearest tile of the square round it that
    /// it may unload at is none (all water), so the passengers take the ship's own tile. With
    /// the ship beside the shore, the square's nearest land tile is taken, the first of equals
    /// in the library sort's order.
    #[test]
    fn one_area_leaves_the_ship_where_it_is_and_the_square_finds_the_shore() {
        with_sea(&mut |world, ship_class| {
            let ship = world.spawn(1, ship_class, 10.5, 32.5, None).unwrap();
            let swimmer = world.spawn(1, ship_class, 12.5, 32.5, None).unwrap();
            let (host, index) = (world.index_of(ship).unwrap(), world.index_of(swimmer).unwrap());
            assert_eq!(world.ship_rendezvous(index, host), ((10, 32), (10, 32)), "all water");
            let near = world.spawn(1, ship_class, 26.5, 32.5, None).unwrap();
            let host = world.index_of(near).unwrap();
            let (own, passengers) = world.ship_rendezvous(index, host);
            assert_eq!(own, (26, 32), "the ship's own tile");
            assert_eq!(passengers.0, 28, "the land two tiles east: {passengers:?}");
            assert!(passengers.1.abs_diff(32) <= 1, "beside it: {passengers:?}");
        });
    }

    /// CanIMove (8012, case 0x1f4c of 0061b677): a ship with a top speed answers true, and the
    /// same class held to a top speed of 0.1 (`_DAT_008254f0`, which the speed must pass)
    /// false. Between the two, the scripted ship takes a passenger from the shore beside it and,
    /// told to unload 30 tiles up the coast and 8 inland, sails to its shore approach and sets
    /// the passenger down on the land there.
    #[test]
    fn can_i_move_answers_by_the_top_speed() {
        with_sea(&mut |world, ship_class| {
            let ship = world.spawn(1, ship_class, 26.5, 44.5, None).unwrap();
            let rider = world.spawn(1, 1, 28.5, 44.5, None).unwrap();
            let host = world.index_of(ship).unwrap();
            assert!(world.condition(host, 8012), "a ship moves");
            order(world, 0, Action::Load { unit: rider, transport: ship });
            for _ in 0..900 {
                world.step();
                if world.aboard(ship).0 == 1 {
                    break;
                }
            }
            assert_eq!(world.aboard(ship), (1, 1), "aboard");
            order(world, 1, Action::Unload { transport: ship, x: 36, y: 14 });
            let mut seen = Vec::new();
            for _ in 0..3000 {
                world.step();
                let action = world.units()[host as usize].action;
                if !seen.contains(&action) {
                    seen.push(action);
                }
                if world.aboard(ship).0 == 0 {
                    break;
                }
            }
            assert_eq!(world.aboard(ship), (0, 0), "set down: {seen:?}");
            let unit = *world.unit(rider).unwrap();
            assert!(unit.x >= 28.0 && unit.y < 24.0, "on the land by the point: {unit:?}");
            world.stats_mut(1, ship_class).maximum_velocity = 0.1;
            assert!(!world.condition(host, 8012), "a ship held to 0.1 does not");
        });
    }
}

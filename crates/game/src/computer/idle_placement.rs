//! Where a computer player's idle, loaded transport lets its passengers out
//! (`ChooseIdlePlacement_00483d97`, read in the disassembly 00483d97..004840c4;
//! `notes/computer_players.md` 5.2.17).
//!
//! A transport that comes back to the personnel with somebody aboard is given an unload goal of
//! its own and held (`+0x341`), so no request takes it while it sails. It is asked at two places:
//! a unit handed back (`FUN_00483a4d`, [`super::personnel`]), before its hold is looked at, and
//! the personnel's 30 s update (`Update_0048294d`, [`super::military`]), for each pooled unit
//! that carries somebody.
//!
//! - **Who** (00483dc6 to 00483e2e): a transport kind with hit points, not frozen, on the map,
//!   in an area, with somebody aboard, whose order (`+0x1ec`) is none or a location.
//! - **A flier** (class flag 1): a random land area, one draw, then up to 21 random points of it.
//! - **A ship** (class flag 4): its own area when that is land, else the land area beside it that
//!   comes first once the areas beside it are scrambled by one draw (none: its own area, with no
//!   draw when nothing lies beside it). Of that area's listed tiles on the body at the ship's
//!   tile, scrambled by another draw, up to 21 from the last.
//! - **The first accepted** by its class after the approach (`ComputeApproachPoints_00615cf5`,
//!   `CanUnloadAtPoint_00615cbc`) is the goal's. None: nothing happens, the draws made.
//! - Any other transport (the land's, the Fortress) is left as it is.
//!
//! The goal is made once, at the transport's own tile, and its point moved to each candidate, so
//! a ship's shore tile stays from one try to the next, as the goal's `+0x2c` does.

use super::transport_group::scramble_seed;
use crate::behavior::{Goal, Target, action};
use crate::continents::{AREAS_MAX, LAND};
use crate::transport::Ferry;
use crate::unload_approach::{Approach, Tiles};
use crate::world::World;

/// The tries a place is looked for in (a counter from 0x14 down to 0).
const TRIES: usize = 21;
/// The unit classes of the fliers' and the ships' transports (`crate::transport::KINDS`).
const FLIER: i32 = 0x11;
const SHIP: i32 = 0x12;

/// `FUN_0042559f`: the areas beside `area`, the last first, scrambled by one draw when there is
/// any; the last of them that is land.
fn land_beside(world: &mut World<'_>, area: u16) -> Option<u16> {
    let mut beside = [0u16; AREAS_MAX];
    let mut count = 0usize;
    for id in (1..=world.continents().count()).rev() {
        if id != area && world.continents().adjacent(area, id) && count < beside.len() {
            beside[count] = id;
            count += 1;
        }
    }
    if count == 0 {
        return None;
    }
    let seed = scramble_seed(world);
    super::aid::scramble(&mut beside[..count], seed);
    let land = |id: &u16| world.continents().area(*id).is_some_and(|a| a.kind == LAND);
    let found = beside[..count].iter().rev().copied().find(land);
    assert!(found != Some(area), "another area");
    assert!(found.is_none_or(|id| id != 0), "an area");
    found
}

impl World<'_> {
    /// `ChooseIdlePlacement_00483d97` for the unit `id`: the unload goal and the hold, when it
    /// is an idle transport with somebody aboard and a place is found. Returns whether one was.
    pub(crate) fn place_idle_transport(&mut self, id: u32) -> bool {
        let Some(index) = self.index_of(id) else { return false };
        let unit = self.units()[crate::map::index(index)];
        let class = self.class_of(&unit).unit_class;
        let idle = matches!(unit.order_goal().target, Target::None | Target::Location { .. });
        if unit.hit_points == 0
            || unit.frozen
            || unit.held
            || !self.loaded_transport(index)
            || !idle
            || self.record_at(signed(unit.tile())) == 0
        {
            return false;
        }
        let own = signed(unit.tile());
        let shore = self.shore_when_made(index, own);
        let found = match class {
            FLIER => self.flier_place(index),
            SHIP => self.ship_place(index, own, shore),
            _ => None,
        };
        let Some(approach) = found else { return false };
        self.push_unload(index, approach);
        self.hold_for_computer(id);
        assert!(self.held_by_computer(unit.owner, id), "held until it is idle again");
        assert!(self.aboard(id).0 > 0, "its passengers still aboard");
        true
    }

    /// The shore tile (`+0x2c`) the goal holds before its first try: the constructor (00615a1f)
    /// clears it and asks for the ship's own tile, which its class refuses on water
    /// (0060766b), so it stays 0, 0 there. A try whose water point is land, as where every tile
    /// of the shore is taken, keeps it (`PickShoreTileNear_00609523`).
    fn shore_when_made(&mut self, index: u32, own: (i32, i32)) -> (i32, i32) {
        let shore =
            if self.accepts(index, own) { self.unload_point(index, own).shore } else { (0, 0) };
        assert!(index < self.unit_count, "a unit slot");
        assert!(own.0 >= 0 && own.1 >= 0, "a tile of the map");
        shore
    }

    /// A flier's place: random points of a random land area.
    fn flier_place(&mut self, index: u32) -> Option<Approach> {
        let area = super::landing::random_land(self)?;
        for _ in 0..TRIES {
            let tile = super::towns::area_random_point(self, area);
            if let Some(approach) = self.accepted_approach(index, tile, (0, 0)) {
                return Some(approach);
            }
        }
        assert!(area != 0, "an area");
        assert!(self.continents().area(area).is_some_and(|a| a.kind == LAND), "of land");
        None
    }

    /// A ship's place: the shore tiles of the land it stands on or beside.
    fn ship_place(
        &mut self,
        index: u32,
        own: (i32, i32),
        mut shore: (i32, i32),
    ) -> Option<Approach> {
        let record = self.record_at(own);
        let ashore = self.continents().area(record).is_some_and(|a| a.kind == LAND);
        let area = if ashore { record } else { land_beside(self, record).unwrap_or(record) };
        let mut tiles = Tiles::new();
        self.tiles_of_body(area, self.body_at(own, true), &mut tiles);
        let count = tiles.as_slice().len();
        if count == 0 {
            return None;
        }
        #[allow(clippy::large_stack_arrays, reason = "a fixed-capacity list, no allocation")]
        let mut order = [0u16; crate::unload_approach::CANDIDATES_MAX as usize];
        for (at, place) in order[..count].iter_mut().enumerate() {
            *place = u16::try_from(at).expect("a bounded list");
        }
        let seed = scramble_seed(self);
        super::aid::scramble(&mut order[..count], seed);
        for at in order[..count].iter().rev().take(TRIES) {
            let tile = tiles.tiles[usize::from(*at)];
            let approach = self.approach_from(index, tile, shore);
            if self.accepts(index, approach.point) {
                return Some(approach);
            }
            shore = approach.shore;
        }
        assert!(record != 0 && area != 0, "in an area");
        assert!(count <= order.len(), "a bounded list");
        None
    }

    /// Whether transport `index`'s class lets it unload at `point`, on the map.
    pub(super) fn accepts(&self, index: u32, (x, y): (i32, i32)) -> bool {
        let on_map = u32::try_from(x).ok().zip(u32::try_from(y).ok());
        let accepted = on_map.is_some_and(|tile| self.transport_unloads_at(index, tile));
        assert!(!accepted || (x >= 0 && y >= 0), "on the map");
        assert!(index < self.unit_count, "a unit slot");
        accepted
    }

    /// The approach to `tile` with the goal's shore tile at `shore`, when its point is accepted.
    fn accepted_approach(
        &mut self,
        index: u32,
        tile: (i32, i32),
        shore: (i32, i32),
    ) -> Option<Approach> {
        let approach = self.approach_from(index, tile, shore);
        let accepted = self.accepts(index, approach.point);
        assert!(accepted || index < self.unit_count, "a unit slot");
        assert!(tile.0 >= 0 && tile.1 >= 0, "a tile of the map");
        accepted.then_some(approach)
    }

    /// The unload goal at `approach` over transport `index`'s head goal (`PushUnitGoal_005f05bd`
    /// with neither keep nor another queue), and PrepareToMove entered.
    pub(super) fn push_unload(&mut self, index: u32, approach: Approach) {
        let (x, y) = approach.point;
        let tile = (u16::try_from(x).expect("on the map"), u16::try_from(y).expect("on the map"));
        let unit = self.units()[crate::map::index(index)];
        if unit.action == 0 {
            // The port's own walk, for a unit with no script.
            let _ = self.unload_goal(unit.owner, index, tile, false);
            return;
        }
        let target = Target::Unload { x: tile.0, y: tile.1, ends: approach.ends() };
        self.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
        self.unit_mut(index).ferry = Ferry::None;
        self.enter(index, action::PREPARE_TO_MOVE);
        assert!(unit.alive, "a living transport");
        assert!(u32::from(tile.0) < self.map().side(), "on the map");
    }
}

/// A tile in the signed coordinates the area records take.
fn signed((x, y): (u32, u32)) -> (i32, i32) {
    let tile = (i32::try_from(x).expect("small map"), i32::try_from(y).expect("small map"));
    assert!(tile.0 >= 0 && tile.1 >= 0, "on the map");
    assert!(tile.0.unsigned_abs() == x, "the same tile");
    tile
}

#[cfg(test)]
mod tests {
    use crate::behavior::{Target, action};
    use crate::command::{Action, Command};
    use crate::map::TILE_CLASS_DEEP_WATER;
    use crate::world::World;
    use crate::world::tests::Fixture;

    /// A sea west of `x = 20` with a ship of class 5 (a transport unloading within 4 tiles), and
    /// the fighters' class 1 land-bound.
    fn sea() -> Fixture {
        let mut fixture = Fixture::sized(32);
        let mut ship = fixture.classes[1];
        ship.unit_class = crate::transport::KINDS[2];
        (ship.transport_capacity, ship.load_range, ship.unload_range) = (4, 3.0, 4.0);
        (ship.combat_type, ship.hit_points) = (None, 100);
        ship.passes = [false; crate::map::TILE_CLASS_COUNT];
        ship.passes[usize::from(TILE_CLASS_DEEP_WATER)] = true;
        fixture.classes.push(ship);
        let fighter = &mut fixture.classes[1];
        (fighter.fits[2], fighter.population) = (true, 1);
        (fighter.inner_collision_sphere, fighter.path_obstacle) = (0.5, true);
        fighter.passes[usize::from(TILE_CLASS_DEEP_WATER)] = false;
        fixture
    }

    /// The ship and a fighter on its way aboard.
    fn at_sea(world: &mut World<'_>) -> (u32, u32) {
        for x in 0..20 {
            for y in 0..world.map().side() {
                world.map_mut().set_class(x, y, TILE_CLASS_DEEP_WATER);
            }
        }
        world.analyze_map();
        let ship = world.spawn(1, 5, 12.5, 24.5, None).unwrap();
        let fighter = world.spawn(1, 1, 24.5, 24.5, None).unwrap();
        (ship, fighter)
    }

    /// The goal's first shore tile (00615a1f): 0, 0 for a ship on water, deep (whose tiles its
    /// class refuses) or shallow (whose area does not touch itself, 0060766b).
    #[test]
    fn a_placed_ship_on_water_holds_no_shore_yet() {
        for class in [TILE_CLASS_DEEP_WATER, crate::map::TILE_CLASS_SHALLOW_WATER] {
            let mut fixture = sea();
            fixture.classes[5].passes = [true; crate::map::TILE_CLASS_COUNT];
            let mut world = fixture.world(3);
            let (ship, fighter) = at_sea(&mut world);
            for x in 11..14 {
                for y in 23..26 {
                    world.map_mut().set_class(x, y, class);
                }
            }
            world.analyze_map();
            world.ensure_sub_sectors();
            let host = world.index_of(ship).unwrap();
            let rider = world.index_of(fighter).unwrap();
            world.board(rider, host);
            assert_eq!(world.aboard(ship), (1, 1), "aboard");
            assert_eq!(world.shore_when_made(host, (12, 24)), (0, 0), "ground {class}");
        }
    }

    /// A pooled ship with nobody aboard is left alone and nothing is drawn. With a fighter aboard
    /// the personnel's update gives it an unload goal on the land beside its sea, with two
    /// draws, holds it and takes it off the pool; it lets the fighter out there. A unit handed
    /// back (`FUN_00483a4d`) is placed the same way, and not pooled.
    #[test]
    fn an_idle_transport_lets_its_passengers_out() {
        let mut fixture = sea();
        let mut world = fixture.world(3);
        let (ship, fighter) = at_sea(&mut world);
        world.personnel[1].insert(5, ship);
        let state = |world: &World<'_>| world.random.state();
        let before = state(&world);
        assert_eq!(world.place_pooled_transports(1), 0, "nobody aboard");
        assert_eq!(state(&world), before, "nothing drawn");
        let tick = world.tick();
        let load = Action::Load { unit: fighter, transport: ship };
        world.order_select(1, fighter, true);
        world.submit(Command { tick, player: 1, sequence: 0, action: load }).unwrap();
        for _ in 0..600 {
            world.step();
        }
        assert_eq!(world.aboard(ship), (1, 1), "aboard");
        let index = world.index_of(ship).unwrap();
        world.unit_mut(index).action = action::IDLE;
        assert_eq!(world.place_pooled_transports(1), 1, "sent to let him out");
        assert!(world.held_by_computer(1, ship), "held");
        assert!(world.personnel[1].entries().is_empty(), "off the pool");
        let Target::Unload { x, y, .. } = world.unit(ship).unwrap().order_goal().target else {
            panic!("an unload goal")
        };
        let land = world.area_at((24, 24));
        assert!(world.on_area_list(land, (i32::from(x), i32::from(y))), "by the land's shore");
        assert!(!world.place_idle_transport(ship), "it has an order now");
        // Handed back while it waits for nobody, it is placed again and stays off the pool.
        let unit = world.unit_mut(index);
        (unit.goal, unit.computer_hold) = (crate::behavior::Goal::default(), false);
        assert!(!world.return_to_personnel(1, ship), "held, so not handed on");
        assert!(world.held_by_computer(1, ship), "placed again");
        assert!(world.personnel[1].entries().is_empty(), "not pooled");
    }
}

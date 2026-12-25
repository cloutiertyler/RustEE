//! The sea herds' hunts (`EEHerd`, `notes/herds.md` 4.2): dolphins following a ship (state 7)
//! and sharks circling a fish (state 9).
//!
//! **The prey list** (`FUN_0049fd8e` with the filter `FUN_0049ff2c` and `FUN_0049ff5f`): the
//! units of the map's region table in the herd's area's box (`EEAIArea+0x34`), cells x outer and
//! y inner, each cell from its last entry back, that move on water (`class+0x5d4` bit 2), stand
//! on the map, live (`+0x3c > 0`) and stand in the herd's area (`FUN_0041e111`). The dolphins
//! take a ship of a player (the owner's `+0x45c` above 0) that is not of unit class 10 or 27
//! and has more than one waypoint left (`+0x8c`); the sharks a unit of object 108, 109 or 211
//! (`class+0x4b8`). The list is neither sorted nor deduplicated (the fourth argument 0), so
//! the region table's order stands ([`World::units_in_box_listed`]).
//!
//! **The dolphins** (`FUN_0049cc37`): in a water area, a ship that no longer qualifies (off
//! the map, one waypoint or none left, sunk) is let go and another drawn from the list
//! (`RandomIndex_004605b6`, `U(0, n − 1)`), its tile kept (`+0x9c`). With a ship, a circle
//! formation of drawn least radius `U(1.25, 2.75)` is laid round its position
//! ([`crate::stalking::circle`]); then each member from the last that is on the map and not
//! frozen takes a location goal and PrepareToMove: within 3 tiles of the ship (squared distance
//! of the positions `+0x13c`, `+0x14c` at most 9, `DAT_008278e4`, unrounded), at one of the
//! ship's next waypoints, `U(1, 7)` ahead and at most as far as it has left; otherwise at a
//! position of the circle drawn `U(0, n − 1)` (`FUN_0049ffdf`).
//!
//! **The sharks** (`TargetFirstPreyInArea_0049d216`): in a water area the old prey is let go,
//! one is drawn from the list, its tile kept, and the herd circles the tile with a radius drawn
//! `U(2, 5)` (`FUN_0049cfbb`): the circle's centre is the tile's middle, at half the depth of
//! its vertex when that lies below 0; when the tile is in the herd's area, every member from
//! the last that is on the map and not frozen has every position of the circle pushed in front
//! of its goals, the last position first, the goal before each kept behind it
//! (`PushUnitGoal_005f05bd` with `keep`), so it swims the ring in order.
//!
//! **State 7** (`FUN_0049f333`): with the ship alive and the hunt time `+0xdc` come, a ship
//! still within 3 tiles of its kept tile leaves things be; otherwise the dolphins follow again
//! and the ship's tile is kept. A ship lost, a time not yet come, or a follow that fails sends
//! the herd back to calm: the prey let go, every member's next wander cleared
//! ([`World::clear_herd_wanders`]) and `+0xdc` drawn from now. **State 9** (`FUN_0049f405`):
//! while the fish lives and the time `+0xe0` has not come, a fish on a new tile is circled
//! again (a new radius drawn) and its tile kept; a circle that fails sends the herd back to
//! calm the same way with `+0xe0`. Once the fish is dead or the time has come, the state does
//! nothing, and the herd stays in it **[sure: as the code reads]**.
//!
//! The circles' goals ask for the position's facing, towards the centre
//! (`crate::stalking::circle_facing`); a shark may fight on the way, a dolphin not. A ship's
//! waypoint's height is 0 but for a last one
//! snapped to a location goal's exact point, which takes the point's (`ship_point_ahead`).

use crate::continents::WATER;
use crate::herds::{CALM, MEMBERS_MAX, NO_UNIT};
use crate::scalar::X87;
use crate::world::World;

/// The herd states this module runs (`+0xc4`).
pub const FOLLOWING: u8 = 7;
pub const CIRCLING: u8 = 9;
/// A herd's update interval.
const DUE_AFTER: u32 = 1000;
/// How near the dolphins must be to their ship, and how far it moves before they follow again,
/// squared (`DAT_008278e4`, 9.0, read from the user's `Empire Earth.exe`).
const NEAR_SQUARED: f32 = 9.0;
/// The circle's least radius round a ship (`DAT_00827588`, `DAT_00827b2c`).
const RING_LOW: f32 = 1.25;
const RING_HIGH: f32 = 2.75;
/// The sharks' radius draw (`FUN_0049d216`, `FUN_0049f405`), and how far ahead along a ship's
/// path the dolphins swim (`FUN_0049cc37`).
const CIRCLE_LOW: u32 = 2;
const CIRCLE_HIGH: u32 = 5;
const AHEAD_LOW: u32 = 1;
const AHEAD_HIGH: u32 = 7;
/// The objects the sharks hunt (`FUN_0049ff5f`: `class+0x4b8` 0x6c, 0x6d or 0xd3).
const FISH: [u16; 3] = [0x6c, 0x6d, 0xd3];
/// The unit classes the dolphins never follow (`class+0x4b4` 10 and 0x1b).
const NOT_FOLLOWED: [i32; 2] = [10, 0x1b];
/// The largest member's sphere starts here (`DAT_0082ab20`), as for the wolves.
const SPHERE_FLOOR: f32 = 0.5;
/// The tile a unit off the map keeps (`+0x1c`, −10,000).
const OFF_MAP: (i32, i32) = (-10_000, -10_000);

const _: () = assert!(CIRCLE_LOW < CIRCLE_HIGH && AHEAD_LOW < AHEAD_HIGH, "ranges upward");
const _: () = assert!(RING_LOW < RING_HIGH, "a range upward");

/// Which hunter a prey list is for (`FUN_0049ff5f`'s filter byte 2, and byte 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hunter {
    Dolphins,
    Sharks,
}

impl World<'_> {
    /// Unit `index`'s tile (`+0x1c`, `+0x20`): the anchor the region table keeps, or −10,000
    /// for a unit off the map.
    pub(crate) fn sea_anchor(&self, index: u32) -> (i32, i32) {
        let tile = self.hot[crate::map::index(index)].tile;
        if tile == crate::contacts::END || self.units[crate::map::index(index)].held {
            return OFF_MAP;
        }
        let xy =
            (i32::try_from(tile % 512).expect("small"), i32::try_from(tile / 512).expect("small"));
        assert!(xy.0 >= 0 && xy.1 >= 0, "a tile of the grid");
        assert!(tile < 512 * 512, "a tile of the largest map");
        xy
    }

    /// The waypoints unit `index` has left (`+0x8c`).
    fn waypoints_left(&self, index: u32) -> u32 {
        let unit = &self.units[crate::map::index(index)];
        let left = unit.waypoints_left();
        assert!(crate::map::index(left) <= crate::paths::PATH_TILES, "a bounded path");
        left
    }

    /// `FUN_0049ff2c` and `FUN_0049ff5f` on unit `index` for `hunter` in `area`.
    fn sea_prey_accepts(&self, index: u32, hunter: Hunter, area: u16) -> bool {
        let unit = &self.units[crate::map::index(index)];
        let class = self.class_of(unit);
        if !crate::collision::on_water(class.unit_class) || unit.held {
            return false;
        }
        let kind = match hunter {
            Hunter::Dolphins => !NOT_FOLLOWED.contains(&class.unit_class) && unit.owner != 0,
            Hunter::Sharks => FISH.contains(&unit.class),
        };
        let (x, y) = self.sea_anchor(index);
        let here = area == 0 || self.herd_area((x, y)) == area;
        let path = hunter == Hunter::Sharks || self.waypoints_left(index) > 1;
        assert!(x >= 0 && y >= 0, "a unit on the map");
        kind && here && path && unit.hit_points > 0
    }

    /// `FUN_0049fd8e`: the units of `area`'s box that `hunter` may take, in the region table's
    /// order, into `found`; returns how many.
    fn sea_prey(
        &self,
        area: u16,
        hunter: Hunter,
        found: &mut [u32; crate::regions::FOUND_MAX],
    ) -> usize {
        let Some(record) = self.continents.area(area) else { return 0 };
        let (x_min, y_min, x_max, y_max) = record.bounds;
        let (x, y) = ((i32::from(x_min), i32::from(x_max)), (i32::from(y_min), i32::from(y_max)));
        let mut accept =
            |index: u32, _: &crate::units::Unit| self.sea_prey_accepts(index, hunter, area);
        let count = self.units_in_box_listed(x, y, &mut accept, found, false);
        assert!(count <= found.len(), "a bounded list");
        assert!(x.0 <= x.1 && y.0 <= y.1, "a box");
        count
    }

    /// Whether the dolphins' ship `id` still qualifies (`FUN_0049cc37`): on the map, more than
    /// one waypoint left, alive.
    fn ship_followed(&self, id: u32) -> Option<u32> {
        let index = self.index_of(id).filter(|_| id != NO_UNIT)?;
        let unit = &self.units[crate::map::index(index)];
        let followed = self.sea_anchor(index) != OFF_MAP
            && self.waypoints_left(index) > 1
            && unit.hit_points > 0;
        assert!(!followed || !unit.held, "on the map");
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        followed.then_some(index)
    }

    /// The members of herd `at` that stand (in join order) and their largest outer collision
    /// sphere, from 0.5, as `EEFCircle::LayoutPositions` reads them.
    fn herd_ring_members(&self, at: usize, out: &mut [u32; MEMBERS_MAX]) -> (usize, f32) {
        let mut count = 0usize;
        let mut largest = SPHERE_FLOOR;
        for member in self.herds.herds[at].members() {
            let Some(unit) = self.unit(member.id) else { continue };
            let sphere = self.rules.classes[usize::from(unit.class)].outer_collision_sphere;
            if largest < sphere {
                largest = sphere;
            }
            out[count] = member.id;
            count += 1;
        }
        assert!(count <= MEMBERS_MAX, "a herd at most");
        assert!(largest >= SPHERE_FLOOR, "from the floor");
        (count, largest)
    }

    /// `FUN_0049cc37`: see the module's documentation. Returns whether the herd follows a ship.
    pub(crate) fn follow_ship(&mut self, at: usize) -> bool {
        let area = self.herds.herds[at].area;
        let water = self.continents.area(area).is_some_and(|a| a.kind == WATER);
        if water && self.ship_followed(self.herds.herds[at].threat).is_none() {
            self.herds.herds[at].threat = NO_UNIT;
            let mut found = [0u32; crate::regions::FOUND_MAX];
            let count = self.sea_prey(area, Hunter::Dolphins, &mut found);
            if count != 0 {
                let drawn = self.random_below(u32::try_from(count).expect("bounded"));
                let index = found[crate::map::index(drawn)];
                let (id, tile) = (self.units[crate::map::index(index)].id, self.sea_anchor(index));
                let herd = &mut self.herds.herds[at];
                (herd.threat, herd.threat_tile) = (id, tile);
            }
        }
        let Some(ship) = self.ship_followed(self.herds.herds[at].threat) else {
            self.herds.herds[at].threat = NO_UNIT;
            return false;
        };
        let mut members = [0u32; MEMBERS_MAX];
        let (count, largest) = self.herd_ring_members(at, &mut members);
        let target = self.units[crate::map::index(ship)];
        let least = self.random_range(RING_LOW, RING_HIGH);
        let mut positions = [[0.0f32; 3]; MEMBERS_MAX];
        let laid = crate::stalking::circle(
            [target.x, target.y, target.z],
            (count, largest, least),
            &mut positions,
        )
        .len();
        for &id in members[..count].iter().rev() {
            let Some(index) = self.index_of(id) else { continue };
            let unit = self.units[crate::map::index(index)];
            if unit.held || unit.frozen {
                continue;
            }
            let dy = X87::load(unit.y) - target.y;
            let dx = X87::load(unit.x) - target.x;
            // Neither goal fights on the way (`+0x30` 1, 0049cf49), and the circle position's
            // facing is asked for.
            let point = if dy * dy + dx * dx <= NEAR_SQUARED || laid == 0 {
                (self.ship_point_ahead(ship), crate::behavior::Facing::NONE)
            } else {
                let drawn = self.random_below(u32::try_from(laid).expect("bounded"));
                let point = positions[crate::map::index(drawn)];
                let centre = [target.x, target.y, target.z];
                (point, crate::stalking::circle_facing(centre, point, false))
            };
            self.send_to_point(id, point, false);
        }
        assert!(laid == count, "a position for each member");
        assert!(self.herds.herds[at].threat == target.id, "the ship is the herd's");
        true
    }

    /// One of ship `index`'s next waypoints for a dolphin (`FUN_0049cc37`): `U(1, 7)` past the
    /// next, at most as many as it has left (`FUN_005e80be`). That many past the next is one
    /// past the path's end, which the original reads from the deque's storage beyond it; the
    /// port takes the path's last **[port]**.
    fn ship_point_ahead(&mut self, index: u32) -> [f32; 3] {
        let left = self.waypoints_left(index);
        let ahead = self.random_integer(AHEAD_LOW, AHEAD_HIGH).min(left);
        let unit = &self.units[crate::map::index(index)];
        let last = usize::from(unit.waypoint_count) - 1;
        let at = (usize::from(unit.waypoint_next) + crate::map::index(ahead)).min(last);
        let (x, y) = unit.waypoint_point(at);
        // The waypoint's height as `PushPathWaypoints` (005ee4e6) laid it: 0 for a searched
        // tile (`DAT_00824e64`; only sea animals' paths are given heights, `crate::path_hooks`),
        // and for the last one `SnapLastWaypoint` (005ee3d2) moved, the goal's point, height
        // included (slot 10).
        let z = unit.waypoint_heights[at];
        assert!(left > 1, "a ship with a path");
        assert!(at <= last, "a waypoint of the path");
        [x, y, z]
    }

    /// `TargetFirstPreyInArea_0049d216`: see the module's documentation. Returns whether the
    /// herd circles a prey.
    pub(crate) fn hunt_with_sharks(&mut self, at: usize) -> bool {
        let area = self.herds.herds[at].area;
        if !self.continents.area(area).is_some_and(|a| a.kind == WATER) {
            return false;
        }
        self.herds.herds[at].threat = NO_UNIT;
        let mut found = [0u32; crate::regions::FOUND_MAX];
        let count = self.sea_prey(area, Hunter::Sharks, &mut found);
        if count == 0 {
            return false;
        }
        let drawn = self.random_below(u32::try_from(count).expect("bounded"));
        let index = found[crate::map::index(drawn)];
        let tile = self.sea_anchor(index);
        let herd = &mut self.herds.herds[at];
        herd.threat = self.units[crate::map::index(index)].id;
        herd.threat_tile = tile;
        let radius = self.random_integer(CIRCLE_LOW, CIRCLE_HIGH);
        let circled = self.circle_tile(at, tile, radius);
        assert!(self.herds.herds[at].threat != NO_UNIT, "a prey drawn");
        assert!(drawn < u32::try_from(count).expect("bounded"), "one of the list");
        circled
    }

    /// `FUN_0049cfbb`: see the module's documentation.
    fn circle_tile(&mut self, at: usize, tile: (i32, i32), radius: u32) -> bool {
        #[allow(clippy::cast_precision_loss, reason = "tiles and radii are small")]
        let (x, y, least) = (tile.0 as f32 + 0.5, tile.1 as f32 + 0.5, radius as f32);
        let side = self.map().side();
        let on = (u32::try_from(tile.0).ok(), u32::try_from(tile.1).ok());
        let (Some(tx), Some(ty)) = on else { return false };
        // The vertex's height, read only for a tile of the map (`FUN_004039ac`).
        let vertex = self.map().tile(tx, ty).and_then(|_| self.map().vertex_height(tx, ty));
        let depth = vertex.filter(|h| *h < 0.0);
        let z = depth.map_or(0.0, |h| h * 0.5);
        if tx >= side || ty >= side || self.herd_area(tile) != self.herds.herds[at].area {
            return false;
        }
        let mut members = [0u32; MEMBERS_MAX];
        let (count, largest) = self.herd_ring_members(at, &mut members);
        let mut positions = [[0.0f32; 3]; MEMBERS_MAX];
        let laid = crate::stalking::circle([x, y, z], (count, largest, least), &mut positions);
        let laid = laid.len();
        let mut circled = false;
        for &id in members[..count].iter().rev() {
            let Some(index) = self.index_of(id) else { continue };
            let unit = self.units[crate::map::index(index)];
            if unit.held || unit.frozen {
                continue;
            }
            circled = true;
            for &point in positions[..laid].iter().rev() {
                // 0049d1a8: its facing asked for, and free to fight on the way.
                let facing = crate::stalking::circle_facing([x, y, z], point, true);
                self.send_to_point(id, (point, facing), true);
            }
        }
        assert!(laid == count, "a position for each member");
        assert!(!circled || count > 0, "only members circle");
        circled
    }

    /// Whether unit `id` lives (`+0x3c` above 0); a unit gone from the table does not.
    fn hunted_lives(&self, id: u32) -> Option<u32> {
        let index = self.index_of(id).filter(|_| id != NO_UNIT)?;
        let lives = self.units[crate::map::index(index)].hit_points > 0;
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        assert!(id != NO_UNIT, "a unit");
        lives.then_some(index)
    }

    /// Herd `at` gives its prey up and is calm again (`FUN_0049f333`, `FUN_0049f405`): every
    /// member's next wander cleared, the hunt timer drawn from `now` into `+0xdc` (the
    /// dolphins) or `+0xe0` (the sharks).
    fn calm_after_hunt(&mut self, at: usize, now: u32, dolphins: bool) {
        self.herds.herds[at].threat = NO_UNIT;
        let count = self.herds.herds[at].members().len();
        self.clear_herd_wanders(at, count);
        self.herds.herds[at].mode = CALM;
        let kind = self.herds.herds[at].kind;
        let animal = *self.animals.of_index(kind).expect("a herd's kind is a record");
        let wait = self
            .random_integer(animal.hunt_minimum.unsigned_abs(), animal.hunt_maximum.unsigned_abs());
        let herd = &mut self.herds.herds[at];
        if dolphins {
            herd.hunt_at = now.wrapping_add(wait);
        } else {
            herd.chase_until = now.wrapping_add(wait);
        }
        assert_eq!(self.herds.herds[at].mode, CALM, "calm again");
        assert_eq!(self.herds.herds[at].threat, NO_UNIT, "the prey let go");
    }

    /// State 7 (`FUN_0049f333`): see the module's documentation.
    pub(crate) fn dolphins_follow(&mut self, at: usize, now: u32) -> u32 {
        let herd = self.herds.herds[at];
        let ship = self.hunted_lives(herd.threat).filter(|_| herd.hunt_at <= now);
        let followed = if let Some(index) = ship {
            let tile = self.sea_anchor(index);
            let moved = rts_engine::points::squared(tile, herd.threat_tile);
            #[allow(clippy::cast_precision_loss, reason = "tile distances are small")]
            if moved as f32 <= NEAR_SQUARED {
                return DUE_AFTER;
            }
            let followed = self.follow_ship(at);
            self.herds.herds[at].threat_tile = tile;
            followed
        } else {
            false
        };
        if !followed {
            self.calm_after_hunt(at, now, true);
        }
        assert!(followed || self.herds.herds[at].mode == CALM, "following or calm");
        assert!(at < usize::from(self.herds.count), "the herd stays");
        DUE_AFTER
    }

    /// State 9 (`FUN_0049f405`): see the module's documentation.
    pub(crate) fn sharks_circle(&mut self, at: usize, now: u32) -> u32 {
        let herd = self.herds.herds[at];
        let fish = self.hunted_lives(herd.threat).filter(|_| now < herd.chase_until);
        if let Some(index) = fish {
            let tile = self.sea_anchor(index);
            if tile != herd.threat_tile {
                let radius = self.random_integer(CIRCLE_LOW, CIRCLE_HIGH);
                let circled = self.circle_tile(at, tile, radius);
                self.herds.herds[at].threat_tile = tile;
                if !circled {
                    self.calm_after_hunt(at, now, false);
                }
            }
        }
        assert!(at < usize::from(self.herds.count), "the herd stays");
        assert!(self.herds.herds[at].mode == CIRCLING || self.herds.herds[at].mode == CALM);
        DUE_AFTER
    }
}

#[cfg(test)]
mod tests {
    //! The sea hunts against `FUN_0049d216`, `FUN_0049cfbb`, `FUN_0049cc37`, `FUN_0049f333`
    //! and `FUN_0049f405`, on a fixture map of deep water, the draws checked against a copy
    //! of the synchronized generator.
    extern crate std;
    use super::*;
    use crate::herds::{Animal, HERDS_MAX, Herd};
    use crate::world::tests::Fixture;
    use rts_engine::random::Random;

    /// The predators' object and the fish's (`class+0x4b8` 0x6c).
    const HUNTER: u16 = 5;
    const FISH_OBJECT: u16 = 0x6c;

    fn record(index: i32) -> Animal {
        Animal {
            index,
            object: i32::from(HUNTER),
            size_minimum: 2,
            size_maximum: 2,
            roam_maximum: 1,
            wander_minimum: 50_000,
            wander_maximum: 60_000,
            hunt_minimum: 20_000,
            hunt_maximum: 30_000,
            newborn_size: 0.5,
            join_distance: 4,
            ..Animal::default()
        }
    }

    /// A map of deep water with two hunters of animal kind `kind` in one herd at its middle,
    /// a fish and a ship of player 1; `body` gets the world, the fish's id and the ship's.
    fn with_hunters(kind: i32, body: impl FnOnce(&mut World<'_>, u32, u32)) {
        let mut fixture = Fixture::sized(12);
        let mut swimmer = fixture.classes[1];
        swimmer.unit_class = 4;
        swimmer.passes = [false; crate::map::TILE_CLASS_COUNT];
        swimmer.passes[usize::from(crate::map::TILE_CLASS_DEEP_WATER)] = true;
        let hunter = crate::classes::Class { family: 0x11, ..swimmer };
        while fixture.classes.len() <= usize::from(FISH_OBJECT) {
            fixture.classes.push(swimmer);
        }
        fixture.classes[usize::from(HUNTER)] = hunter;
        let mut storage = std::vec![Herd::EMPTY; HERDS_MAX];
        let records = [record(kind)];
        let mut world = fixture.world(9);
        let side = world.map().side();
        for x in 0..side {
            for y in 0..side {
                world.map_mut().set_class(x, y, crate::map::TILE_CLASS_DEEP_WATER);
            }
        }
        world.analyze_map();
        world.set_animals(&records, &mut storage);
        world.spawn(0, HUNTER, 11.5, 11.5, None).unwrap();
        world.spawn(0, HUNTER, 12.5, 11.5, None).unwrap();
        world.assign_herds(0);
        let fish = world.spawn(0, FISH_OBJECT, 14.5, 12.5, None).unwrap();
        let ship = world.spawn(1, 6, 12.5, 13.5, None).unwrap();
        world.step();
        assert_eq!(world.herds().all().len(), 1, "one herd");
        let herd = &mut world.herds.herds[0];
        (herd.due, herd.mode, herd.threat, herd.hunt_at) = (u32::MAX, CALM, NO_UNIT, 0);
        herd.members.iter_mut().for_each(|m| m.wander_at = u32::MAX);
        body(&mut world, fish, ship);
    }

    /// The sharks take the area's one fish (a draw of one), keep its tile, draw the circle's
    /// radius and circle it; every member has the whole ring pushed in front of its goals.
    #[test]
    fn sharks_circle_the_fish_of_their_water() {
        with_hunters(10, |world, fish, _| {
            let mut expected = Random::with_state(world.random_state());
            assert!(world.hunt_with_sharks(0), "a fish to circle");
            assert_eq!(expected.integer_stored(0, 0), 0, "the one fish");
            let _radius = expected.integer_stored(2, 5);
            assert_eq!(world.random_state(), expected.state(), "the pick, then the radius");
            let herd = world.herds().all()[0];
            assert_eq!(herd.threat, fish, "the fish is the herd's");
            assert_eq!(herd.threat_tile, (14, 12), "its tile kept");
        });
    }

    /// State 9 does nothing while the fish keeps its tile, circles again with a new radius
    /// when it moves, and once the time has come stays as it is.
    #[test]
    fn state_9_follows_the_fish_until_its_time() {
        with_hunters(10, |world, fish, _| {
            assert!(world.hunt_with_sharks(0));
            world.herds.herds[0].mode = CIRCLING;
            world.herds.herds[0].chase_until = 10_000;
            let state = world.random_state();
            assert_eq!(world.sharks_circle(0, 5_000), DUE_AFTER);
            assert_eq!(world.random_state(), state, "the fish has not moved");
            let index = world.index_of(fish).unwrap();
            world.units[crate::map::index(index)].x = 15.5;
            world.moved(index);
            let mut expected = Random::with_state(world.random_state());
            world.sharks_circle(0, 5_000);
            let _radius = expected.integer_stored(2, 5);
            assert_eq!(world.random_state(), expected.state(), "a new radius");
            assert_eq!(world.herds().all()[0].threat_tile, (15, 12), "the new tile kept");
            assert_eq!(world.herds().all()[0].mode, CIRCLING, "still circling");
            world.units[crate::map::index(index)].x = 16.5;
            world.moved(index);
            let state = world.random_state();
            world.sharks_circle(0, 10_000);
            assert_eq!(world.random_state(), state, "its time has come: nothing");
            assert_eq!(world.herds().all()[0].mode, CIRCLING, "and the herd stays");
        });
    }

    /// The dolphins follow nothing while no ship has a path; given one with three waypoints,
    /// they draw it, the ring's radius and, for each member near it, a waypoint ahead.
    #[test]
    fn dolphins_follow_a_ship_with_a_path() {
        with_hunters(11, |world, _, ship| {
            let state = world.random_state();
            assert!(!world.follow_ship(0), "no ship under way");
            assert_eq!(world.random_state(), state, "and no draw");
            let index = world.index_of(ship).unwrap();
            let unit = &mut world.units[crate::map::index(index)];
            unit.waypoints[..3].copy_from_slice(&[(12, 14), (12, 15), (12, 16)]);
            (unit.waypoint_count, unit.waypoint_next) = (3, 0);
            let mut expected = Random::with_state(world.random_state());
            assert!(world.follow_ship(0), "the ship under way");
            assert_eq!(expected.integer_stored(0, 0), 0, "the one ship");
            let _least = expected.range(RING_LOW, RING_HIGH);
            // Both dolphins are within 3 tiles of the ship: each a waypoint ahead.
            let _ = (expected.integer_stored(1, 7), expected.integer_stored(1, 7));
            assert_eq!(world.random_state(), expected.state(), "ship, radius, two waypoints");
            assert_eq!(world.herds().all()[0].threat, ship, "the ship is the herd's");
        });
    }

    /// A dolphin's point ahead takes the ship's waypoint with its height: 0 for a searched
    /// tile, the location goal's point's for the last waypoint snapped to it (`005ee3d2`).
    #[test]
    fn a_point_ahead_keeps_the_snapped_waypoints_height() {
        with_hunters(11, |world, _, ship| {
            let index = world.index_of(ship).unwrap();
            let unit = &mut world.units[crate::map::index(index)];
            unit.waypoints[..3].copy_from_slice(&[(12, 14), (12, 15), (12, 16)]);
            // One past the next is the last whatever is drawn: two left.
            (unit.waypoint_count, unit.waypoint_next) = (3, 1);
            let point = crate::behavior::Point::exact(12.25, 16.75, 0.5);
            let facing = crate::behavior::Facing::NONE;
            let target = crate::behavior::Target::Location { x: 12, y: 16, point, facing };
            unit.goal = crate::behavior::Goal { target, player: true, attempts: 0 };
            unit.snapped = Some((2, 12.25, 16.75));
            unit.waypoint_heights[2] = 0.5;
            assert_eq!(world.ship_point_ahead(index), [12.25, 16.75, 0.5], "the snapped point");
            let unit = &mut world.units[crate::map::index(index)];
            (unit.snapped, unit.waypoint_heights[2]) = (None, 0.0);
            assert_eq!(world.ship_point_ahead(index), [12.5, 16.5, 0.0], "a tile's centre");
        });
    }

    /// State 7 lets the ship be while it stays within 3 tiles of its kept tile, and goes calm
    /// (the members' wanders cleared, the hunt time drawn from now) once the ship has no path.
    #[test]
    fn state_7_lets_go_of_a_ship_without_a_path() {
        with_hunters(11, |world, _, ship| {
            let index = world.index_of(ship).unwrap();
            let unit = &mut world.units[crate::map::index(index)];
            unit.waypoints[..3].copy_from_slice(&[(12, 14), (12, 15), (12, 16)]);
            (unit.waypoint_count, unit.waypoint_next) = (3, 0);
            assert!(world.follow_ship(0));
            world.herds.herds[0].mode = FOLLOWING;
            let state = world.random_state();
            assert_eq!(world.dolphins_follow(0, 1_000), DUE_AFTER);
            assert_eq!(world.random_state(), state, "the ship is near its tile");
            world.units[crate::map::index(index)].x = 5.5;
            world.moved(index);
            world.units[crate::map::index(index)].waypoint_next = 2;
            let mut expected = Random::with_state(world.random_state());
            world.dolphins_follow(0, 1_000);
            let _shuffle = expected.integer_stored(0, 1);
            let wait = expected.integer_stored(20_000, 30_000);
            assert_eq!(world.random_state(), expected.state(), "the shuffle, then the wait");
            let herd = world.herds().all()[0];
            assert_eq!((herd.mode, herd.threat), (CALM, NO_UNIT), "calm again");
            assert_eq!(herd.hunt_at, 1_000 + wait.unsigned_abs(), "from now");
        });
    }
}

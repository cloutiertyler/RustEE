//! The sea sub-group's post (`ChooseSeaGuardPost_0045462a`, the sea branch of
//! `ChooseSubGroupPostByKind_004564fb`; `notes/computer_players.md` 5.2.12), read in the
//! disassembly.
//!
//! Its first test (`FUN_00456069`) clears the location and answers false, so it never takes.
//! Then **[sure: 004546ef..00454905]**: one fraction (`URandom::Generate`, unstored) not above
//! 0.25 (`DAT_00825450`) looks for the enemy's ships: the sub-group's most common area (slot 46)
//! is searched for the units of the group's target player (`+0x48`, through the commander's file
//! on it, `CollectFlaggedPlayerUnitsInArea_0047d11c`: its unit list from the head, each with a
//! complex part, hit points and a class that may enter deep water, `+0x5d7`, on the map and in
//! the area). With none, the area's neighbours (`CollectAdjacentIds_00425541`, the adjacency row
//! listed from the last id down) are walked from the back to the first water area (kind 2), the
//! lowest id's, whose ships are searched instead. With ships, one draw `U(0, n − 1)` picks one:
//! the post is a kind 7 task (go after it) at its tile.
//!
//! Failing that **[sure: 00454905..00454af0]**: one more fraction, compared with 1.0 and so
//! never refusing. With tasks on the combat manager's list, a fraction under
//! `max(0.9, 0.05 n + 0.5)` (`computer::tasks::chance`) asks `ChooseRandomTaskInRegion` (00470160,
//! bytes 0 and 1) for one in the area. Failing that, the area's record: a water area is guarded
//! at a random point of its own (kind 1, `EEAIArea::GetRandomPoint` 004115b4, a draw); another
//! has its neighbours walked from the back, and **every** water one among them takes the post in
//! turn, each with its own random point, so the highest id's point is kept. With nothing, the
//! caller's kind 8 at the sub-group's point. The task is handed over through slot 5 once. The
//! post kind (`+0x1d8`) is not touched, and the task's mode is the fresh task's 0.
//!
//! The list holds the player's projectiles as it does its units, so a shell over the water is one
//! of the ships. A unit held inside another has no tile on the map, so an airplane in its carrier or
//! airport is none, though one flying over the water is.
//!
//! Stand-in, marked: at most [`SHIPS_MAX`] ships are listed.

use super::tasks::{Chosen, Grounds};
use crate::world::World;

/// Ships listed at most from one area: every unit and every shot a player can have, since a shell
/// over the water counts as one. 101 seen.
pub const SHIPS_MAX: usize = 8192;
/// The chance of looking for the enemy's ships (`DAT_00825450`).
const SHIP_CHANCE: f32 = 0.25;
/// The second fraction's bound (`DAT_008254dc`), never refused.
const ALWAYS: f32 = 1.0;
const _: () = assert!(SHIP_CHANCE < ALWAYS, "a quarter");

/// The post chosen: a ship to go after, a task from the combat manager's list, or a point of a
/// water area to hold.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Post {
    Ship {
        tile: (u16, u16),
        ship: u32,
    },
    Listed(Chosen),
    /// A random tile of the water area `id`, which the location names (kind 1, 00454a5c).
    Area {
        tile: (u16, u16),
        id: u16,
    },
}

/// The tile (`+0x1c`, `+0x20`, a footprint's low corner) of the unit or projectile `id` when it
/// has hit points, a complex part (`+0x30`) and may enter deep water; none for a bare scaffold,
/// a simple unit that may stand anywhere, nor for a unit held inside another, an airplane in
/// its carrier or airport say, whose tile is (-10000, -10000) (`TakeUnitOffMap_005ef8a8`), off the
/// map that 0047d11c asks for.
fn afloat(world: &World<'_>, id: u32) -> Option<(u32, u32)> {
    let deep = usize::from(crate::map::TILE_CLASS_DEEP_WATER);
    if let Some(unit) = world.unit(id) {
        let class = world.class_of(unit);
        let ship = unit.alive && unit.hit_points > 0 && class.passes[deep];
        let complex = crate::units::is_complex(class, unit.class);
        return (ship && complex && !unit.held).then(|| world.anchor(unit));
    }
    let (class, hit_points, (x, y)) = world.projectile_listed(id)?;
    let owner = u8::try_from(id >> 24).expect("an owner's byte");
    let flies = hit_points > 0 && world.kind(owner, class).passes[deep];
    assert!(usize::from(owner) < crate::world::PLAYER_COUNT_MAX, "a player slot");
    assert!(x >= 0 && y >= 0, "a projectile's tile");
    flies.then(|| u32::try_from(x).ok().zip(u32::try_from(y).ok())).flatten()
}

/// `CollectFlaggedPlayerUnitsInArea_0047d11c`: `enemy`'s units in its list's order that have
/// hit points, may enter deep water and stand on the map in `area` (any with 0), into `ships`;
/// returns how many. The list holds the player's projectiles too, so a shell in flight over the
/// area is one of its ships, a bug of the original's.
fn ships_in(world: &World<'_>, enemy: u8, area: u16, ships: &mut [u32; SHIPS_MAX]) -> usize {
    let side = world.map().side();
    let mut count = 0usize;
    for id in world.owner_list_ids(enemy) {
        // ORIGINAL BUG: a projectile over the water counts as a ship to go after (0047d11c).
        let Some((x, y)) = afloat(world, id) else { continue };
        let on_map = x < side && y < side;
        if on_map && (area == 0 || world.area_at((x, y)) == area) {
            crate::room::push("ships to go after", &mut ships[..], &mut count, id);
        }
    }
    assert!(count <= SHIPS_MAX, "bounded");
    assert!(ships[..count].iter().all(|s| afloat(world, *s).is_some()), "listed ships");
    count
}

/// One of `count` listed ships drawn (`FUN_005531c2(0, n − 1)`), as a kind 7 post.
fn draw_ship(world: &mut World<'_>, ships: &[u32]) -> Option<Post> {
    let count = u32::try_from(ships.len()).expect("bounded");
    let drawn = world.random_below(count);
    let ship = ships[crate::map::index(drawn)];
    let (x, y) = afloat(world, ship)?;
    let tile = (u16::try_from(x).ok()?, u16::try_from(y).ok()?);
    assert!(drawn < count, "one of them");
    assert!(ship != 0, "a listed ship");
    Some(Post::Ship { tile, ship })
}

/// Whether area `id` is a water area (`+0xd8` 2).
fn water(world: &World<'_>, id: u16) -> bool {
    let water = world.continents().area(id).is_some_and(|a| a.kind == crate::continents::WATER);
    assert!(!water || id != 0, "area 0 is no area");
    assert!(!water || world.continents().area(id).is_some(), "a record");
    water
}

/// A random point of area `id` as a tile (`GetRandomPoint`, a draw).
fn area_point(world: &mut World<'_>, id: u16) -> Option<(u16, u16)> {
    let (x, y) = super::towns::area_random_point(world, id);
    let side = world.map().side();
    let inside = |v: i32| u32::try_from(v).is_ok_and(|v| v < side);
    let tile = (inside(x) && inside(y))
        .then(|| (u16::try_from(x).expect("on the map"), u16::try_from(y).expect("on the map")));
    assert!(id != 0, "an area");
    assert!(tile.is_none_or(|t| u32::from(t.0) < side), "on the map");
    tile
}

/// `ChooseSeaGuardPost` (0045462a) for a sea sub-group of `player`'s group against `enemy`,
/// whose units stand mostly in `area` (slot 46): the post, or `None` for the caller's kind 8.
pub(super) fn choose(world: &mut World<'_>, (player, enemy): (u8, u8), area: u16) -> Option<Post> {
    if world.random_quotient() <= SHIP_CHANCE {
        #[allow(clippy::large_stack_arrays, reason = "a fixed-capacity list, no allocation")]
        let mut ships = [0u32; SHIPS_MAX];
        let mut count = ships_in(world, enemy, area, &mut ships);
        if count == 0 {
            let neighbour = (area != 0)
                .then(|| world.continents().touching(area).find(|id| water(world, *id)))
                .flatten();
            if let Some(neighbour) = neighbour {
                count = ships_in(world, enemy, neighbour, &mut ships);
            }
        }
        if count > 0 {
            return draw_ship(world, &ships[..count]);
        }
    }
    let _never_above = world.random_quotient() <= ALWAYS;
    let listed = world.tasks.of(player).len();
    if listed > 0 {
        let chance = super::tasks::chance(u32::try_from(listed).expect("bounded"));
        if world.random_quotient() < chance
            && let Some(chosen) =
                super::tasks::choose_in_area(world, player, (area, Grounds::WATER))
        {
            return Some(Post::Listed(chosen));
        }
    }
    world.continents().area(area)?;
    if water(world, area) {
        return area_point(world, area).map(|tile| Post::Area { tile, id: area });
    }
    let mut post = None;
    for id in 1..=world.continents().count() {
        if world.continents().adjacent(area, id) && water(world, id) {
            post = area_point(world, id).map(|tile| Post::Area { tile, id });
        }
    }
    assert!(area != 0, "a recorded area");
    assert!(post.is_none() || world.continents().count() > 0, "a neighbour");
    post
}

#[cfg(test)]
mod tests {
    use super::{Post, SHIPS_MAX, choose, draw_ship, ships_in};
    use crate::computer::attack_regions::{ENTRIES_MAX, Region};
    use crate::world::tests::Fixture;

    /// A 64-tile map with a lake of deep water, x 30 to 39 and y 26 to 37, player 2's ship on it
    /// at (35, 32). Asked for its own water area, the sea post either goes after the ship (the
    /// first fraction at most 0.25) or holds a random point of the water; asked for the land, the
    /// ship is found through the land's water neighbour, or that neighbour is held. Over a few seeds both happen, and a seed gives one answer.
    #[test]
    fn a_sea_post_goes_after_a_ship_or_holds_the_water() {
        let deep = usize::from(crate::map::TILE_CLASS_DEEP_WATER);
        let mut seen = [0u32; 2];
        for seed in 0..24u32 {
            let mut answers = [None; 2];
            for answer in &mut answers {
                let mut fixture = Fixture::sized(32);
                fixture.players = 3;
                fixture.classes[3] = fixture.classes[1];
                fixture.classes[3].passes = [false; rts_engine::map::TILE_CLASS_COUNT];
                fixture.classes[3].passes[deep] = true;
                let mut world = fixture.world(seed);
                for y in 26..38 {
                    for x in 30..40 {
                        let deep = crate::map::TILE_CLASS_DEEP_WATER;
                        assert!(world.map_mut().set_class(x, y, deep), "on the map");
                    }
                }
                world.analyze_map();
                let ship = world.spawn(2, 3, 35.5, 32.5, None).unwrap();
                let (water, land) = (world.area_at((35, 32)), world.area_at((20, 32)));
                assert!(water != 0 && land != 0 && water != land, "two areas");
                for area in [water, land] {
                    match choose(&mut world, (1, 2), area) {
                        Some(Post::Ship { tile, ship: found }) => {
                            assert_eq!((tile, found), ((35, 32), ship), "the ship");
                            seen[0] += 1;
                        }
                        Some(Post::Area { tile, .. }) => {
                            let at = (u32::from(tile.0), u32::from(tile.1));
                            assert_eq!(world.area_at(at), water, "a point of the water");
                            seen[1] += 1;
                        }
                        other => panic!("seed {seed}: {other:?}"),
                    }
                }
                *answer = Some(world.random_state());
            }
            assert_eq!(answers[0], answers[1], "seed {seed}: one answer");
        }
        assert!(seen[0] > 0 && seen[1] > 0, "both posts: {seen:?}");
    }

    /// A simple unit that may stand on the water, as a bare scaffold may, is no ship.
    #[test]
    fn a_simple_unit_on_the_water_is_no_ship() {
        let deep = usize::from(crate::map::TILE_CLASS_DEEP_WATER);
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        for (class, kind) in [(2, 1), (3, 2)] {
            fixture.classes[class] = fixture.classes[1];
            fixture.classes[class].unit_class = kind;
            fixture.classes[class].passes[deep] = true;
        }
        let mut world = fixture.world(3);
        world.spawn(2, 2, 20.5, 32.5, None).unwrap();
        #[allow(clippy::large_stack_arrays, reason = "a fixed-capacity list, no allocation")]
        let mut ships = [0; SHIPS_MAX];
        assert_eq!(ships_in(&world, 2, 0, &mut ships), 0, "a scaffold");
        let ship = world.spawn(2, 3, 30.5, 32.5, None).unwrap();
        assert_eq!(ships_in(&world, 2, 0, &mut ships), 1, "and a ship");
        assert_eq!(ships[0], ship);
    }

    /// Land between two lakes: the ships gone after are the lowest id's lake's, the first met from
    /// the back of a list made from the last id down (00425541), and the point held, which every
    /// lake replaces in turn, the highest's.
    #[test]
    fn a_land_post_meets_the_lowest_lake_first() {
        let deep = crate::map::TILE_CLASS_DEEP_WATER;
        let mut seen = [0u32; 2];
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[3] = fixture.classes[1];
        fixture.classes[3].passes = [false; rts_engine::map::TILE_CLASS_COUNT];
        fixture.classes[3].passes[usize::from(deep)] = true;
        let mut world = fixture.world(3);
        for y in 26..38 {
            for x in (14..22).chain(42..50) {
                assert!(world.map_mut().set_class(x, y, deep), "on the map");
            }
        }
        world.analyze_map();
        let ships = [17.5, 45.5].map(|x| world.spawn(2, 3, x, 32.5, None).unwrap());
        let lakes = [(17, 32), (45, 32)].map(|tile| world.area_at(tile));
        let land = world.area_at((32, 32));
        assert!(lakes[1] != 0 && lakes[1] < lakes[0], "the east labelled first");
        for draw in 0..48u32 {
            match choose(&mut world, (1, 2), land) {
                Some(Post::Ship { ship, .. }) => {
                    assert_eq!(ship, ships[1], "the lowest id's");
                    seen[0] += 1;
                }
                Some(Post::Area { tile: (x, y), .. }) => {
                    assert_eq!(world.area_at((x.into(), y.into())), lakes[0], "the highest id's");
                    seen[1] += 1;
                }
                other => panic!("draw {draw}: {other:?}"),
            }
        }
        assert!(seen[0] > 0 && seen[1] > 0, "both posts: {seen:?}");
    }

    /// A ship of three tiles is in the area of the tile it keeps, its footprint's low corner
    /// (`+0x1c`, `+0x20`, 0047d11c): with its middle on the lake's first column it is on the
    /// land's, and the post of one wholly on the lake is that corner.
    #[test]
    fn a_wide_ship_is_where_its_low_corner_is() {
        let deep = crate::map::TILE_CLASS_DEEP_WATER;
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[3] = fixture.classes[1];
        fixture.classes[3].tile_size = 3;
        fixture.classes[3].passes[usize::from(deep)] = true;
        let mut world = fixture.world(3);
        for y in 26..38 {
            for x in 30..40 {
                assert!(world.map_mut().set_class(x, y, deep), "on the map");
            }
        }
        world.analyze_map();
        let afloat = world.spawn(2, 3, 35.5, 32.5, None).unwrap();
        let ashore = world.spawn(2, 3, 30.5, 32.5, None).unwrap();
        let (water, land) = (world.area_at((30, 32)), world.area_at((29, 31)));
        assert!(water != land && land != 0, "two areas");
        for (area, ship) in [(water, afloat), (land, ashore)] {
            #[allow(clippy::large_stack_arrays, reason = "a fixed-capacity list, no allocation")]
            let mut ships = [0u32; SHIPS_MAX];
            assert_eq!(ships_in(&world, 2, area, &mut ships), 1, "one in each");
            assert_eq!(ships[0], ship, "by its corner");
        }
        let post = draw_ship(&mut world, &[afloat]);
        assert_eq!(post, Some(Post::Ship { tile: (34, 31), ship: afloat }), "its corner");
    }

    /// An airplane inside its carrier or airport is no ship to go after: its tile is off the map
    /// (005ef8a8, 0047d11c), wherever it was last. In air game 9002 (tick 6,021) NeoEE drew from
    /// three, passing over two airplanes indoors, and its fleet stayed on the carrier; the port
    /// counted those two and went after an airplane.
    #[test]
    fn an_airplane_indoors_is_no_ship() {
        let deep = crate::map::TILE_CLASS_DEEP_WATER;
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[3] = fixture.classes[1];
        fixture.classes[3].passes[usize::from(deep)] = true;
        let mut world = fixture.world(3);
        for y in 26..38 {
            for x in 30..40 {
                assert!(world.map_mut().set_class(x, y, deep), "on the map");
            }
        }
        world.analyze_map();
        let ids = [33.5, 35.5, 37.5].map(|x| world.spawn(2, 3, x, 32.5, None).unwrap());
        let indoors = world.index_of(ids[1]).unwrap();
        world.unit_mut(indoors).held = true;
        let water = world.area_at((33, 32));
        for area in [water, 0] {
            #[allow(clippy::large_stack_arrays, reason = "a fixed-capacity list, no allocation")]
            let mut ships = [0u32; SHIPS_MAX];
            let count = ships_in(&world, 2, area, &mut ships);
            assert_eq!(&ships[..count], &[ids[0], ids[2]], "the two on the map");
        }
    }

    /// A projectile that struck in the units' walk is only queued for delete, so until the
    /// tick's deletions (`DeleteQueuedUnits` 0055f947) it is on its owner's list, where the
    /// computer players' walks meet it: a torpedo, which keeps its hit point, is a ship on its
    /// tile (0047d11c), widens the player's box (0047cbcc, which asks for hit points) and makes a
    /// region (0047d2e1, which does not). A shell, its hit points gone, makes the region alone.
    #[test]
    fn a_projectile_that_struck_in_the_tick_is_listed_still() {
        let deep = crate::map::TILE_CLASS_DEEP_WATER;
        for lives in [true, false] {
            let mut fixture = Fixture::sized(32);
            fixture.players = 3;
            fixture.classes[1].unit_class = 5;
            fixture.classes[1].range = 6.0;
            fixture.classes[1].reload_milliseconds = 500_000;
            fixture.classes[1].projectile = 3;
            fixture.classes[3].acceleration = 2.0;
            fixture.classes[3].unit_class = 9;
            fixture.classes[3].hit_points = 1;
            fixture.classes[3].passes[usize::from(deep)] = true;
            let mut world = fixture.world(3);
            world.set_war(2, 1, true);
            let gunner = world.spawn(2, 1, 33.5, 32.5, None).unwrap();
            let target = world.spawn(1, 1, 37.5, 32.5, None).unwrap();
            let at = [gunner, target].map(|id| world.index_of(id).unwrap());
            world.strike(at[0], at[1]);
            let shell = world.shots()[0].id;
            // Its remains lay at (40, 34) and reached Dead in this tick's walk.
            let shot = world.shots()[0];
            world.added.ticking = true;
            world.remains[0] = crate::remains::Remains {
                id: shell,
                owner: 2,
                class: 3,
                hit_points: i32::from(lives),
                tile: (40, 34),
                action: crate::death::UNIT_ROTTING,
                activation: 1,
                list_place: shot.list_place,
                ..crate::remains::Remains::default()
            };
            world.remains_count = 1;
            world.shot_count = 0;
            world.remains_turn(shell);
            world.clear_gone_remains();
            assert!(world.remains().is_empty(), "dead");
            assert_eq!(world.projectile_listed(shell), Some((3, i32::from(lives), (40, 34))));
            #[allow(clippy::large_stack_arrays, reason = "a fixed-capacity list, no allocation")]
            let mut ships = [0u32; SHIPS_MAX];
            let count = ships_in(&world, 2, 0, &mut ships);
            assert_eq!(ships[..count].contains(&shell), lives, "a ship by its hit point");
            let area = super::super::attack_choice::measured_bounds(&world, 2);
            assert_eq!(area, if lives { [34, 33, 40, 32] } else { [32, 33, 33, 32] }, "the box");
            #[allow(clippy::large_stack_arrays, reason = "a fixed-capacity list, no allocation")]
            let mut regions = [Region::default(); ENTRIES_MAX];
            let count = super::super::attack_regions::list(&world, 1, 2, &mut regions);
            let there = regions[..count].iter().any(|region| region.tile == (40, 34));
            assert!(there, "a region either way");
            world.delete_queued();
            assert_eq!(world.projectile_listed(shell), None, "deleted");
        }
    }

    /// A projectile is a unit on its owner's list, so one in flight over the area whose class may
    /// enter deep water is listed among the ships, in its place there (0047d11c asks only hit
    /// points, that flag and the tile), and can be the post: in hunted game 40009 (tick 3409)
    /// NeoEE listed a shell before four ships. One of a class that may not is passed by.
    #[test]
    fn a_shell_over_the_water_counts_as_a_ship() {
        let deep = crate::map::TILE_CLASS_DEEP_WATER;
        for flies in [true, false] {
            let mut fixture = Fixture::sized(32);
            fixture.players = 3;
            fixture.classes[1].unit_class = 5;
            fixture.classes[1].range = 6.0;
            fixture.classes[1].reload_milliseconds = 500_000;
            fixture.classes[1].projectile = 3;
            fixture.classes[1].passes[usize::from(deep)] = true;
            fixture.classes[3].acceleration = 2.0;
            fixture.classes[3].unit_class = 9;
            fixture.classes[3].hit_points = 1;
            fixture.classes[3].passes[usize::from(deep)] = flies;
            let mut world = fixture.world(3);
            for y in 26..38 {
                for x in 30..42 {
                    assert!(world.map_mut().set_class(x, y, deep), "on the map");
                }
            }
            world.analyze_map();
            world.set_war(2, 1, true);
            let gunner = world.spawn(2, 1, 33.5, 32.5, None).unwrap();
            let target = world.spawn(1, 1, 37.5, 32.5, None).unwrap();
            let at = [gunner, target].map(|id| world.index_of(id).unwrap());
            world.strike(at[0], at[1]);
            let shell = world.shots()[0].id;
            let water = world.area_at((33, 32));
            #[allow(clippy::large_stack_arrays, reason = "a fixed-capacity list, no allocation")]
            let mut ships = [0u32; SHIPS_MAX];
            let count = ships_in(&world, 2, water, &mut ships);
            let expected = [gunner, shell];
            assert_eq!(&ships[..count], &expected[..1 + usize::from(flies)], "in its order");
            if flies {
                let tile = world.shot_tile(&world.shots()[0]);
                let tile = (u16::try_from(tile.0).unwrap(), u16::try_from(tile.1).unwrap());
                let post = draw_ship(&mut world, &[shell]);
                assert_eq!(post, Some(Post::Ship { tile, ship: shell }), "where it flies");
            }
        }
    }
}

//! Units in the way of a building being laid (`CanPlaceBuilding_00638d2a` through
//! `FUN_00638d96`, `notes/economy.md` 3.1): the objects on a tile are classed by
//! `FUN_0062e5d2` as no obstacle, one that will move, or one that stays, and only one that stays
//! refuses the site (`GetTileBlockers_00629759`). Nothing is moved when the site is laid: the
//! builders wait for the movers in `BuildSiteValid` (0060d12a, not ported).
//!
//! A player's Build command (`EEMBuildUnit::Execute` 004b3d85) asks this of the one tile its
//! point names, with the classifier's "ordered" flag set, so any unit that can move is a mover;
//! the placement ghost (`EECanPlace` from `FUN_005f4189`) asks it of every footprint tile with
//! the flag clear, so only the player's own and allied units that can move, and others' units
//! under way, are movers. Computer players lay foundations directly (`FUN_0062ef8a`) and ask
//! nothing.

use crate::units::Unit;
use crate::world::World;

/// Objects that never stand in a placement's way (`FUN_0062e5d2`): 0x104 and patrol points.
const NEVER_IN_THE_WAY: [u16; 2] = [0x104, 0xdf];
/// The animal family (`dbfamily` 17, class `+0x4c4` = 0x11): one without attack moves aside.
const ANIMAL_FAMILY: i32 = 0x11;
/// How far from a tile a unit whose footprint covers it may stand: half the largest footprint.
const REACH: f32 = 9.0;

const _: () = assert!(REACH >= 8.0, "half of a sixteen-tile footprint");

/// How a unit on a site's tile is classed (`FUN_0062e5d2`'s 0, 1 and 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Obstacle {
    /// Not in the way: off the map, dead and not a resource, a flier, or an object that never is.
    None,
    /// In the way, but it will move aside.
    Moves,
    /// In the way for good: the site cannot be laid.
    Stays,
}

/// The unit class of what stands though it has no hit points: trees, mines, bushes.
const RESOURCE_CLASS: i32 = 1;

impl World<'_> {
    /// Whether `unit` is never in the way of a `placing` building, whoever places it
    /// (`FUN_0062e5d2`'s returns of 0 that do not ask the player): held, or at exactly 0 hit
    /// points (`+0x3c`, so a building left below 0 is in the way, [`Unit::spent`]) and not of unit
    /// class 1 (the trees, the mines and the bushes; an animal's body is out of the way), or
    /// deleted, which is on no tile's list for the test to find (`EEPlayer::virtual_14`
    /// 00559db2, from `DeleteQueuedUnits` 0055f947), a felled tree or an empty mine too; an
    /// object 0x104 or 0xdf; a class whose byte `+0x5fb` is set (most map ambients,
    /// `Class::never_in_the_way`); a flier above its tile's stored lowest height
    /// (`RTSTile+0x10`), so one landed on it is in the way; or an object in the placed class's
    /// overlap set (`+0x59c`, `UnitSetContains_004a7618`). Set 0 holds nothing: the loader
    /// (`FUN_0052c0a3`) makes a set only for a record whose id is at least 1 and leaves record
    /// 0's slot null, and `UnitSetContains` answers false for a null slot.
    pub fn never_in_the_way(&self, unit: &Unit, placing: u16) -> bool {
        let class = self.kind(unit.owner, unit.class);
        let some = unit.signed_hit_points() != 0;
        let standing = (some || class.unit_class == RESOURCE_CLASS) && !unit.held && !unit.deleted;
        let overlap = self.rules.classes.get(usize::from(placing)).map_or(0, |c| c.overlap_set);
        let overlaps = overlap > 0 && self.rules.catalog.in_set(overlap, unit.class);
        assert!(overlap >= 0 || !overlaps, "no negative set holds a class");
        assert!(usize::from(unit.class) < self.rules.classes.len(), "a class of the rules");
        !standing
            || NEVER_IN_THE_WAY.contains(&unit.class)
            || class.never_in_the_way
            || class.can_fly && self.above_its_tile(unit)
            || overlaps
    }

    /// Whether `unit` is above its tile's stored lowest height.
    fn above_its_tile(&self, unit: &Unit) -> bool {
        let (x, y) = unit.tile();
        let side = self.map().side();
        assert!(unit.z.is_finite(), "a height");
        assert!(x < 512 && y < 512, "a tile of the largest map");
        x >= side || y >= side || unit.z > self.map().lowest(x, y)
    }

    /// How `unit` stands in the way of a `placing` building laid by `player` (`FUN_0062e5d2`
    /// with a player). With `ordered` (a Build command's test), any unit able to move or under
    /// way moves aside; without it, the player's own and allied units able to move, and others'
    /// units under way. An animal without attack moves aside too.
    ///
    /// "Under way" is the physics action 0 (`+0x264`, following waypoints: 0062e5d2 tests the
    /// body's `+0x264` for 0, read 2026-11-28), and "able to move" the body's physics speed
    /// `+0xac` above 0; a stance other than 0 toward the owner is taken as being at war with
    /// it. **[gap]** Not read: the test through class slot 0x54 (a
    /// building), body slot 0x58 and player slot 0x74 that lets some other players' buildings
    /// pass; a flier counts as in the air whatever its height.
    pub fn obstacle(&self, unit: &Unit, (player, placing): (u8, u16), ordered: bool) -> Obstacle {
        // A person does not learn of another player's foundation that is not begun: it is not in
        // the way (slots 0x54 and 0x58, the player's slot 0x74).
        let secret = unit.owner != player
            && self.is_human(player)
            && crate::sight::waiting_to_begin(unit)
            && crate::units::is_building(self.class_of(unit));
        if secret || self.never_in_the_way(unit, placing) {
            return Obstacle::None;
        }
        let class = self.kind(unit.owner, unit.class);
        let friendly = unit.owner == player || !self.at_war(player, unit.owner);
        let under_way = unit.physics == crate::behavior::physics::Physics::Walk;
        let able = class.maximum_velocity > 0.0;
        let moves = ((ordered || !friendly) && under_way)
            || ((ordered || friendly) && able)
            || (class.family == ANIMAL_FAMILY && class.attack == 0.0);
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        assert!(!able || class.maximum_velocity.is_finite(), "a speed");
        if moves { Obstacle::Moves } else { Obstacle::Stays }
    }

    /// How many projectiles on `tile`'s list stay in the way of a `placing` building of
    /// `player`'s, and how many move aside. A projectile is a complex unit on the list like
    /// another, and `FUN_0062e5d2` has no test that passes it over: one in flight, with hit
    /// points and physics action 0, moves aside, whoever shot it; a spent one of no hit points
    /// is not in the way **[sure: probed in the emulated NeoEE, game 98007, a shot over a wall
    /// piece's site at tick 11,851 held the builder a tick]**. No projectile's class flies
    /// (`+0x5fd`), and none is an animal.
    pub(crate) fn projectiles_in_way(
        &self,
        tile: (u32, u32),
        (player, placing): (u8, u16),
        ordered: bool,
    ) -> (usize, usize) {
        let overlap = self.rules.classes.get(usize::from(placing)).map_or(0, |c| c.overlap_set);
        let (mut staying, mut moving) = (0usize, 0usize);
        self.each_projectile_on(tile, &mut |shot| {
            let class = self.kind(shot.owner, shot.class);
            let overlaps = overlap > 0 && self.rules.catalog.in_set(overlap, shot.class);
            if !shot.standing || class.never_in_the_way || overlaps {
                return;
            }
            let friendly = shot.owner == player || !self.at_war(player, shot.owner);
            let able = class.maximum_velocity > 0.0;
            let aside = ((ordered || !friendly) && shot.flying) || ((ordered || friendly) && able);
            if aside {
                moving += 1;
            } else {
                staying += 1;
            }
        });
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        assert!(usize::from(placing) < self.rules.classes.len(), "a class of the rules");
        (staying, moving)
    }

    /// Whether a unit that stays (`Obstacle::Stays`) covers `tile` with its footprint, for a
    /// `placing` building laid by `player` (`GetTileBlockers_00629759`).
    pub fn tile_blocked(
        &self,
        tile: (u16, u16),
        (player, placing): (u8, u16),
        ordered: bool,
    ) -> bool {
        let mut blocked = false;
        let center = (f32::from(tile.0) + 0.5, f32::from(tile.1) + 0.5);
        let (x, y) = (u32::from(tile.0), u32::from(tile.1));
        self.each_near(crate::lookup::around(center, REACH), &mut |_, unit: &Unit| {
            if blocked || !unit.x.is_finite() || !unit.y.is_finite() {
                return;
            }
            let size = self.class_of(unit).tile_size.clamp(1, 16);
            let (low_x, low_y) = unit.corner(size);
            let covers = (low_x..low_x + size).contains(&x) && (low_y..low_y + size).contains(&y);
            blocked = covers && self.obstacle(unit, (player, placing), ordered) == Obstacle::Stays;
        });
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        assert!(x < 1 << 16 && y < 1 << 16, "a tile");
        blocked || self.projectiles_in_way((x, y), (player, placing), ordered).0 > 0
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::Obstacle;
    use crate::world::tests::Fixture;

    /// A Build command whose corner tile holds a citizen (class 2) is laid, the citizen moving
    /// aside; one whose corner tile lies under a standing town center (class 4, three tiles
    /// across) is refused, the building staying. The ghost's test (not ordered) lets the
    /// player's own citizen pass too. Two runs give the same checksum.
    #[test]
    fn a_build_on_a_mover_is_laid_and_under_a_building_refused() {
        let run = || {
            let mut checksum = 0;
            crate::behavior::citizens::tests::with_fixture(
                |_| {},
                |world| {
                    checksum = build_on_a_mover(world);
                },
            );
            checksum
        };
        assert_eq!(run(), run(), "two runs agree");
    }

    /// [`a_build_on_a_mover_is_laid_and_under_a_building_refused`] on a world whose citizens run
    /// the script; returns its checksum after a tick.
    fn build_on_a_mover(world: &mut crate::world::World<'_>) -> u64 {
        world.set_stockpile(1, [100_000; crate::world::STOCKPILE_SLOTS]);
        let citizen = world.spawn(1, 2, 3.5, 5.5, None).unwrap();
        let builder = world.spawn(1, 2, 5.5, 3.5, None).unwrap();
        let town = world.spawn(1, 4, 7.5, 6.5, None).unwrap();
        let standing = world.unit(town).unwrap();
        let mover = world.unit(citizen).unwrap();
        assert_eq!(world.obstacle(standing, (1, 4), true), Obstacle::Stays);
        assert_eq!(world.obstacle(mover, (1, 4), true), Obstacle::Moves);
        assert_eq!(world.obstacle(mover, (1, 4), false), Obstacle::Moves, "the player's own");
        assert!(world.tile_blocked((6, 5), (1, 4), true), "under the town center");
        assert!(world.tile_blocked((8, 7), (1, 4), false), "its far corner too");
        assert!(!world.tile_blocked((3, 5), (1, 4), true), "the citizen moves aside");
        let sites = |world: &crate::world::World<'_>| {
            world.units().iter().filter(|u| u.alive && u.foundation).count()
        };
        world.command_build(1, builder, (4, (3, 5)), false);
        assert_eq!(sites(world), 1, "laid over the citizen");
        world.command_build(1, builder, (4, (6, 5)), false);
        assert_eq!(sites(world), 1, "refused under the town center");
        world.step();
        world.checksum()
    }

    /// An enemy's (player 1's, for player 2's building) citizen is in the way of a ghost (not ordered) unless it is under way, which is
    /// its physics action 0 (`FUN_0062e5d2` tests `+0x264`), not its speed: walking from rest
    /// it moves aside, coasting to a stop it stays.
    #[test]
    fn an_enemy_is_under_way_while_its_physics_walks() {
        use crate::behavior::physics::Physics;
        let mut fixture = Fixture::new();
        let mut world = fixture.world(7);
        world.set_war(2, 1, true);
        let enemy = world.spawn(1, 2, 3.5, 5.5, None).unwrap();
        let index = world.index_of(enemy).unwrap();
        (world.unit_mut(index).physics, world.unit_mut(index).speed) = (Physics::Walk, 0.0);
        let walking = *world.unit(enemy).unwrap();
        assert_eq!(world.obstacle(&walking, (2, 4), false), Obstacle::Moves, "walks from rest");
        (world.unit_mut(index).physics, world.unit_mut(index).speed) = (Physics::Stop, 1.0);
        let stopping = *world.unit(enemy).unwrap();
        assert_eq!(world.obstacle(&stopping, (2, 4), false), Obstacle::Stays, "coasts to a stop");
        assert_eq!(world.obstacle(&stopping, (2, 4), true), Obstacle::Moves, "ordered: able");
    }

    /// A world-owned building (class 4, three tiles across) covers tile (6, 5). It stays in the
    /// way of a building of class 4 or 3 until its class carries the ambient byte `+0x5fb`
    /// (`never_in_the_way`), and it never is for class 3 once class 3's overlap set (2) holds
    /// class 4. Set 0 is taken as holding nothing, even when its bits say otherwise. Two runs
    /// give the same checksum.
    #[test]
    fn ambients_and_overlapped_objects_are_never_in_the_way() {
        let run = |ambient: bool| {
            let mut fixture = Fixture::new();
            let mut set = [0u64; crate::effects::SET_WORDS];
            set[0] = 1 << 4;
            fixture.sets = std::vec![set, [0; crate::effects::SET_WORDS], set];
            fixture.classes[4].never_in_the_way = ambient;
            fixture.classes[3].overlap_set = 2;
            fixture.classes[2].overlap_set = 0;
            let mut world = fixture.world(7);
            let building = world.spawn(0, 4, 7.5, 6.5, None).unwrap();
            let standing = world.unit(building).unwrap();
            let expected = if ambient { Obstacle::None } else { Obstacle::Stays };
            assert_eq!(world.obstacle(standing, (1, 4), false), expected);
            assert_eq!(world.obstacle(standing, (1, 3), true), Obstacle::None, "overlapped");
            assert_eq!(world.never_in_the_way(standing, 2), ambient, "set 0 holds nothing");
            assert_eq!(world.tile_blocked((6, 5), (1, 4), false), !ambient);
            assert_eq!(world.tile_blocked((6, 5), (1, 2), true), !ambient);
            assert!(!world.tile_blocked((6, 5), (1, 3), false), "class 3 overlaps it");
            world.step();
            world.checksum()
        };
        assert_eq!(run(false), run(false), "two runs agree");
        assert_eq!(run(true), run(true), "two runs agree");
    }

    /// What `FUN_0062e5d2` overlooks: an animal's body (a resource, not of unit class 1), a
    /// flier in the air but not one on the ground, and another player's foundation that is not
    /// begun when a person lays the building. A tree without hit points stands.
    #[test]
    fn bodies_fliers_aloft_and_secret_sites_are_overlooked() {
        let mut fixture = Fixture::new();
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(7);
        let tree = world.spawn(0, 3, 3.5, 5.5, None).unwrap();
        let mut body = *world.unit(tree).unwrap();
        (body.alive, body.hit_points) = (false, 0);
        assert!(world.never_in_the_way(&body, 4), "an animal's body");
        world.stats_mut(0, 3).unit_class = super::RESOURCE_CLASS;
        assert!(!world.never_in_the_way(&body, 4), "a tree without hit points");
        let flier = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let mut flier = *world.unit(flier).unwrap();
        world.stats_mut(1, 1).can_fly = true;
        flier.z = 3.0;
        assert!(world.never_in_the_way(&flier, 4), "in the air");
        flier.z = 0.0;
        assert!(!world.never_in_the_way(&flier, 4), "landed");
        let site = world.spawn(1, 4, 7.5, 6.5, None).unwrap();
        let mut site = *world.unit(site).unwrap();
        (site.foundation, site.begun) = (true, false);
        assert_eq!(world.obstacle(&site, (1, 4), false), Obstacle::Stays, "its own site");
        site.owner = 0;
        assert_eq!(world.obstacle(&site, (1, 4), false), Obstacle::None, "another's, secret");
        site.begun = true;
        assert_eq!(world.obstacle(&site, (1, 4), false), Obstacle::Stays, "begun, in sight");
    }

    /// Ground is free again once what stood there is deleted: a tree with no wood left stands
    /// in the way until the tick's deletions, then a building may be laid where it was, by a
    /// player and by the world (a trigger's unit). The checksums of two runs agree.
    #[test]
    fn the_ground_under_a_deleted_tree_is_free() {
        let run = || {
            let mut fixture = Fixture::new();
            let mut world = fixture.world(7);
            world.stats_mut(0, 3).unit_class = super::RESOURCE_CLASS;
            let tree = world.spawn(0, 3, 3.5, 5.5, None).unwrap();
            let index = world.index_of(tree).unwrap();
            let none = world.placer(None, false);
            assert!(world.tile_blocked((3, 5), (1, 4), false), "the tree stands");
            assert!(!world.can_place(&none, 4, (3, 5), false), "for the world too");
            let unit = world.unit_mut(index);
            (unit.alive, unit.hit_points, unit.amount) = (false, 0, 0);
            assert!(world.tile_blocked((3, 5), (1, 4), false), "until it is deleted");
            world.delete_queued();
            assert!(world.units()[index as usize].deleted, "gone");
            assert!(!world.tile_blocked((3, 5), (1, 4), false), "a player may build");
            assert!(world.can_place(&none, 4, (3, 5), false), "a trigger's unit fits");
            world.checksum()
        };
        assert_eq!(run(), run(), "two runs agree");
    }
}

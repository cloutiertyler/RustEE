//! Airplanes and animals of the air and the sea off the map (`notes/movement.md` 6.2).
//!
//! Their step has no collision (`EEPMAirplane::UpdateMovement` 0054aa2b,
//! `EEPMAirAnimal::UpdateMovement` 0054a5ae, `EEPMSeaAnimal::UpdateMovement` 00550ab2), and its commit (`FUN_0063854f`) floors the new
//! position to a tile: on the map the transformation is committed as any unit's
//! (`EEComplexUnit::CommitTransformation_005f043b`, which takes a new cruise altitude on a new
//! tile); off it (no tile there, off the grid or outside the map's diamond) the position is
//! kept all the same (`GETransformation::operator=` on the unit's `+0x130`) and the unit is set
//! on the tile `RTSMap::TileAtPosition_005185ca` gives, the map's nearest
//! (`GETerrainMesh::GetClosestTile`, [`crate::closest_tile`]), with no new cruise altitude. So
//! a bird or an airplane flying on past the edge leaves the map, standing for its lists and its
//! sight on the edge tile nearest it, and comes back the same way; an eagle whose herd leaves
//! the map (`crate::herd_leaving`) flies off it and is counted off by its position.
//!
//! The port keeps that tile on the unit ([`crate::units::Unit::off_map`]), which
//! [`crate::units::Unit::tile`] and the tile lists ([`crate::contacts::anchor`]) read. A point
//! so far away that the nearest tile is itself off the grid (beyond a map's width, the
//! original then lists no tile) keeps the tile the unit stood on **[port]**.

use crate::world::World;

impl World<'_> {
    /// The tile of the map `(x, y)` is over (`MapGetTile_004039ac` of its floors), `None` off it:
    /// off the grid, or outside the map's diamond.
    pub(crate) fn tile_over(&self, (x, y): (f32, f32)) -> Option<(u32, u32)> {
        assert!(x.is_finite() && y.is_finite(), "a point");
        let floor = crate::closest_tile::floor;
        let found = crate::closest_tile::tile_of(self.map(), (floor(x), floor(y)));
        assert!(found.is_none_or(|(x, _)| x < self.map().side()), "on the grid");
        found
    }

    /// The height of the ground under `point` (`PointWithTerrainHeight_004c0201`): the mesh's on
    /// the map, off it the point's own.
    pub(crate) fn ground_under(&self, point: [f32; 3]) -> f32 {
        let [x, y, z] = point;
        assert!(z.is_finite(), "a height");
        let mesh = self.tile_over((x, y)).and_then(|_| self.map().height_at(x, y));
        let ground = mesh.unwrap_or(z);
        assert!(ground.is_finite(), "a height");
        ground
    }

    /// The tile unit `index` stands on at `point` when it is an airplane, an air or a sea animal
    /// whose point has no tile of the map (`FUN_0063854f`'s second branch): the map's nearest,
    /// or the tile it stands on now when even that lies off the grid. `None` for any other
    /// unit, and for a point on the map.
    pub(crate) fn off_map_tile(&self, index: u32, point: (f32, f32)) -> Option<(u16, u16)> {
        let unit = &self.units()[crate::map::index(index)];
        let unit_class = self.class_of(unit).unit_class;
        if !crate::physics::airborne(unit_class) && !crate::swimming::swims(unit_class) {
            return None;
        }
        assert!(point.0.is_finite() && point.1.is_finite(), "a point");
        let floor = crate::closest_tile::floor;
        let on_map = |(x, y): (i64, i64)| {
            let tile = u32::try_from(x).ok().zip(u32::try_from(y).ok())?;
            self.map().tile(tile.0, tile.1).map(|_| tile)
        };
        if on_map((floor(point.0), floor(point.1))).is_some() {
            return None;
        }
        let nearest = on_map(crate::closest_tile::closest_tile(self.map(), point));
        let tile = nearest.unwrap_or_else(|| unit.tile());
        assert!(self.map().tile(tile.0, tile.1).is_some(), "a tile of the map");
        let narrow = |v: u32| u16::try_from(v).expect("a map's tiles");
        Some((narrow(tile.0), narrow(tile.1)))
    }
}

#[cfg(test)]
mod tests {
    use crate::world::tests::Fixture;

    /// A bird off the map keeps the map's nearest tile as its own (`+0x1c`, `+0x20`), also
    /// for what asks its anchor: a citizen sent to gather from it takes its goal's point at
    /// that tile's centre (`EEUGGather::EEUGGather` 0060f6a4), where the position's own tile
    /// has no centre (the Early Helladic script's panic at tick 18,677: a startled eagle past
    /// the diamond's edge but inside the map's square).
    #[test]
    fn a_gather_from_a_bird_off_the_map_aims_at_its_tile() {
        let mut fixture = Fixture::sized(16);
        fixture.classes[1].unit_class = crate::physics::AIR_ANIMAL;
        let mut world = fixture.world(2);
        let column = world.map().side() / 2;
        let row = (0..world.map().side()).find(|&y| world.map().tile(column, y).is_some()).unwrap();
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        let start = (column as f32 + 0.5, row as f32 + 0.5);
        let id = world.spawn(1, 1, start.0, start.1, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.relocate(index, 0.5, 0.5);
        let bird = world.units()[crate::map::index(index)];
        assert!(world.map().tile(0, 0).is_none(), "the square's corner is off the diamond");
        let tile = bird.off_map.expect("off the map");
        assert_eq!(world.anchor_tile(&bird), (u32::from(tile.0), u32::from(tile.1)));
        let point = world.made_gather_point(Some(id), None);
        assert_eq!((point.0, point.1), (f32::from(tile.0) + 0.5, f32::from(tile.1) + 0.5));
    }

    /// The footprint of a bird off the map lies on the tile it keeps: the approach to it
    /// (0062cf6a) and the ring round it (`GetSurroundingTiles` 00620a1c) both read `+0x1c`.
    /// Found by calling them in NeoEE on a bird at (57.46, -1.84), whose tile was (67, 7) and
    /// the port's answer round (57, 0), outside the diamond.
    #[test]
    fn the_footprint_of_a_bird_off_the_map_is_its_tile() {
        let mut fixture = Fixture::sized(16);
        fixture.classes[1].unit_class = crate::physics::AIR_ANIMAL;
        let mut world = fixture.world(2);
        let column = world.map().side() / 2;
        let row = (0..world.map().side()).find(|&y| world.map().tile(column, y).is_some()).unwrap();
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        let start = (column as f32 + 0.5, row as f32 + 0.5);
        let id = world.spawn(1, 1, start.0, start.1, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.relocate(index, start.0 - 3.0, -1.5);
        let bird = world.units()[crate::map::index(index)];
        let tile = bird.off_map.expect("off the map");
        assert_eq!(world.footprint(&bird), ((i32::from(tile.0), i32::from(tile.1)), 1));
        let mut ring = crate::behavior::places::Ring::new();
        world.surrounding_tiles(&bird, &mut ring);
        let near = |(x, y): &(i32, i32)| {
            (x - i32::from(tile.0)).abs() <= 1 && (y - i32::from(tile.1)).abs() <= 1
        };
        assert!(ring.tiles().iter().all(near), "round that tile");
    }

    /// A bird off the map is on the list of the tile it keeps, however far off it has flown
    /// (`SetTile` 00616f9d), newest first with the others there. Found in hunt seed 40009 at tick
    /// 11,171: an eagle at (11.2, 11.5) headed NeoEE's list of a mine's waiting tiles from its
    /// tile (20, 21), so the scramble (0040cfc7) woke another of the three citizens waiting.
    #[test]
    fn a_bird_far_off_the_map_is_on_its_tiles_list() {
        let mut fixture = Fixture::sized(64);
        fixture.classes[1].unit_class = crate::physics::AIR_ANIMAL;
        let mut world = fixture.world(2);
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        let middle = (world.map().side() / 2) as f32 + 0.5;
        let bird = world.spawn(1, 1, middle, middle, None).unwrap();
        let bird = world.index_of(bird).unwrap();
        world.relocate(bird, 2.5, 2.5);
        let kept = world.units()[crate::map::index(bird)].off_map.expect("off the map");
        let tile = (u32::from(kept.0), u32::from(kept.1));
        assert!(tile.0 > 11 && tile.1 > 11, "over nine tiles off on both axes: {tile:?}");
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        let at = (tile.0 as f32 + 0.5, tile.1 as f32 + 0.5);
        let walker = world.spawn(1, 2, at.0, at.1, None).unwrap();
        let walker = world.index_of(walker).unwrap();
        let mut listed = crate::lookup::tile_units();
        let count = world.listed_on(tile, &mut listed);
        let stamp = |at: u32| world.units()[crate::map::index(at)].listed;
        let mut both = [bird, walker];
        both.sort_by_key(|at| core::cmp::Reverse(stamp(*at)));
        assert_eq!(listed[..count], both, "the bird and the walker, the newest first");
        assert_eq!(world.listed_on((2, 2), &mut listed), 0, "on no list where it flies");
    }

    /// A flier past the grid's low edge has a position below 0. A citizen still turns to face it
    /// there, and a power cast on it (Time Warp takes airplanes) still leads to a tile of the
    /// map: both once asserted that the position was on the map, which stopped the game.
    #[test]
    fn a_flier_below_zero_is_faced_and_cast_at() {
        use crate::behavior::{Goal, Target};
        let mut fixture = Fixture::sized(16);
        fixture.classes[1].unit_class = crate::physics::AIR_ANIMAL;
        let mut world = fixture.world(2);
        let middle = world.map().side() / 2;
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        let centre = middle as f32 + 0.5;
        let flier = world.spawn(1, 1, centre, centre, None).unwrap();
        let walker = world.spawn(1, 2, centre, centre, None).unwrap();
        let (flier_at, walker_at) =
            (world.index_of(flier).unwrap(), world.index_of(walker).unwrap());
        world.relocate(flier_at, -1.5, centre);
        assert!(world.units()[crate::map::index(flier_at)].off_map.is_some(), "off the map");
        world.face_unit(walker_at, flier_at);
        let walker = world.unit_mut(walker_at);
        assert!((walker.yaw - core::f32::consts::FRAC_PI_2).abs() < 1.0e-5, "toward -x");
        let target = Target::Cast { target: flier, x: 0, y: 8, power: 0 };
        walker.goal = Goal { target, player: true, attempts: 0 };
        let walker = *walker;
        assert_eq!(world.cast_destination(&walker), Some((0, middle)), "held to the map");
    }

    /// A flier past the map's low edges is attacked as any other: the goal aims at where it
    /// flies, below 0 (0061fc51 and 0054da82 read its transformation with no test of its place),
    /// and a direct weapon, a thrown projectile and a missile are each fired at it and land. A
    /// swing entered at a startled eagle off the map once asserted that it was on it, which
    /// stopped the game (mixed game 309 at tick 11,351).
    #[test]
    fn a_flier_below_zero_is_attacked() {
        use crate::behavior::{Goal, Target, action};
        for (projectile, kind) in [(0, 0), (3, 0), (3, crate::missiles::MISSILE_KIND)] {
            for beyond in [(-1.5, 8.5), (8.5, -1.5), (-0.25, -0.25)] {
                let mut fixture = Fixture::sized(16);
                fixture.classes[1].unit_class = crate::physics::AIR_ANIMAL;
                fixture.classes[2].range = 6.0;
                fixture.classes[2].projectile = projectile;
                let flown = &mut fixture.classes[3];
                (flown.unit_class, flown.acceleration) = (kind, 2.0);
                (flown.maximum_velocity, flown.maximum_angular_velocity) = (1.0, 1.0);
                let mut world = fixture.world(2);
                let flier = world.spawn(1, 1, 8.5, 8.5, None).unwrap();
                let hunter = world.spawn(0, 2, 8.5, 8.5, None).unwrap();
                world.set_war(0, 1, true);
                let (flies, hunts) =
                    (world.index_of(flier).unwrap(), world.index_of(hunter).unwrap());
                world.relocate(flies, beyond.0, beyond.1);
                let tile = world.units()[crate::map::index(flies)].off_map.expect("off the map");
                let target = Target::Unit { id: flier, tile };
                world.unit_mut(hunts).goal = Goal { target, player: true, attempts: 0 };
                let unit = world.units()[crate::map::index(hunts)];
                assert_eq!(world.aim_point(&unit), Some(beyond), "where it flies");
                world.enter(hunts, action::FACE_ENEMY_UNIT);
                world.enter(hunts, action::ATTACK_ENEMY_UNIT);
                world.strike(hunts, flies);
                assert!(projectile == 0 || !world.shots().is_empty(), "in flight");
                for _ in 0..80 {
                    world.step();
                }
                assert!(world.unit(hunter).is_some_and(|unit| unit.alive), "played on");
            }
        }
    }

    /// An eagle flying straight on with no waypoint (`free_flight`, as 0054a5ae flies with none)
    /// from beside the map's corner crosses the edge and flies on off the map: its position
    /// keeps the whole step each tick, its tile is the map's nearest, on the map, and it comes
    /// back to its own tile when moved onto the map again. A unit of any other class is never
    /// off the map.
    #[test]
    fn a_bird_flies_on_past_the_edge() {
        let mut fixture = Fixture::sized(16);
        fixture.classes[1].unit_class = crate::physics::AIR_ANIMAL;
        fixture.classes[1].maximum_velocity = 2.0;
        fixture.classes[1].maximum_angular_velocity = 1.0;
        let mut world = fixture.world(2);
        let column = world.map().side() / 2;
        let row = (0..world.map().side()).find(|&y| world.map().tile(column, y).is_some()).unwrap();
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        let start = (column as f32 + 0.5, row as f32 + 1.5);
        let id = world.spawn(1, 1, start.0, start.1, None).unwrap();
        let index = world.index_of(id).unwrap();
        // Facing −y, toward the edge row 0.
        world.unit_mut(index).yaw = core::f32::consts::PI;
        world.relocate(index, start.0, start.1);
        let mut left = false;
        for _ in 0..200 {
            let before = world.units()[crate::map::index(index)];
            world.free_flight(index);
            let unit = world.units()[crate::map::index(index)];
            assert!(unit.y <= before.y, "flies on toward −y");
            let (tx, ty) = unit.tile();
            assert!(world.map().tile(tx, ty).is_some(), "stands on a tile of the map");
            let floor = crate::closest_tile::floor;
            let own = u32::try_from(floor(unit.x)).ok().zip(u32::try_from(floor(unit.y)).ok());
            let on = own.is_some_and(|(x, y)| world.map().tile(x, y).is_some());
            assert_eq!(unit.off_map.is_none(), on, "off the map exactly when its tile is");
            left |= !on;
        }
        let unit = world.units()[crate::map::index(index)];
        assert!(left && unit.y < -5.0, "far off the map: {}", unit.y);
        world.relocate(index, start.0, start.1);
        let unit = world.units()[crate::map::index(index)];
        assert_eq!(unit.off_map, None, "back on the map");
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "on the map")]
        let own = (start.0 as u32, start.1 as u32);
        assert_eq!(unit.tile(), own, "its own tile");
        assert!(world.off_map_tile(index, (start.0, -3.0)).is_some(), "a bird");
        let walker = world.spawn(1, 2, start.0, start.1, None).unwrap();
        let walker = world.index_of(walker).unwrap();
        assert_eq!(world.off_map_tile(walker, (start.0, -3.0)), None, "not a flier");
    }
}

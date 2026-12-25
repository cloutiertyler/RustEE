//! The placement test (`FUN_00638d96`, `notes/economy.md` 3.1.1): whether an object of a class
//! may be set down on a tile, by a player or by no one. Every caller reaches it through
//! `CanPlaceBuilding_00638d2a` (or `FUN_00638d4f`, its twin outside the editor), which passes
//! no unit, so the unit's own-area branch never runs; and none reads the "movers" byte the test
//! writes last (`FUN_006297c1`), so neither is ported.
//!
//! The test, for class `c` on tile `(x, y)` **[sure]**:
//!
//! 1. The tile is on the map (`FUN_004039ac`).
//! 2. When `c` cannot enter deep water (`c+0x5d7`, tile class 1) and the caller did not pass
//!    the "unchecked" flag, a player whose selection holds units must place on the area its
//!    selection stands on (`EESelectedGroup::GetContinent` 005f93f3), unless that area is
//!    water (`EEAIContinent+0xd8` = 2) or has no record.
//! 3. Unchecked aside, a player other than the world's (`RTSPlayer+0x466`, set by the
//!    constructor 0055f7f6 for every number but 0) must have explored the tile or see the
//!    whole map (`TileIsExploredByPlayer` 00404a8a).
//! 4. The four neighbours `(x + 1, y)`, `(x − 1, y)`, `(x, y − 1)`, `(x, y + 1)` are on the map.
//! 5. `c` enters the tile's class (`c+0x5d6 + class`).
//! 6. The tile is flat, unless `c` builds on elevation (`c+0x5ff`; `FUN_00518610`).
//! 7. No object on the tile stays in the way (`GetTileBlockers_00629759`, `crate::sites`).
//!
//! The callers and their arguments (player, unchecked, ordered):
//!
//! | Caller | Player | Unchecked | Ordered |
//! | --- | --- | --- | --- |
//! | A Build command (`EEMBuildUnit::Execute` 004b3d85, pushing 1 then 0 at 004b3e9d), its one tile | the sender | no | yes |
//! | The placement ghost (`FUN_005f4189` through `FUN_00638d4f`), each footprint tile | the person | no | no |
//! | `CanPlaceBuildingOnRect_0062e940` from the computer players (`+0x138`) | the computer | no | no |
//! | `CanPlaceBuildingOnRect_0062e940` from a trigger's placement (`PickTargetPoint`) | none | no | no |
//! | `ScatterTerrainObjects_00598b7a` (the editor's terrain brush) | the world's | no | no |
//!
//! The editor's own ghost (`FUN_00638d4f` while editing) and `EESEAPlaceUnit` take another test,
//! `FUN_00638fb3` ([`World::editor_can_place`]) **[sure]**, for class `c` by player `p` on tile
//! `(x, y)`, the new unit standing at point `q`:
//!
//! 1. A gate (object 0x167) skips to step 6.
//! 2. The tile is on the map. When the editor's mouse rests on a unit of `p` that carries
//!    (`class+0x54c` above 0) with room for `c` (`+0x2a4` against `c+0x558`) and may carry it
//!    (`CanBeCarriedBy_0061e3e7`), the unit goes aboard: steps 3 to 5 are skipped **[gap: the
//!    port's editor puts nothing aboard, so the branch is not taken]**.
//! 3. `c` enters the tile's class, and the tile is flat unless `c` builds on elevation.
//! 4. No object on the tile stays in the way of `p` (`GetTileBlockers_00629759`, unordered).
//! 5. A class of tile size below 2 that is not a building and is complex (`c+0x4b0` 1 or object
//!    0xdf) must not overlap a unit listed in the region cells round the tile's
//!    (`FUN_006391b8`: cells `x / 3 − 1 ..= x / 3 + 1` by `y / 3 − 1 ..= y / 3 + 1`, each unit
//!    farther from `q` than half the two inner collision spheres, `class+0x474`, or of an
//!    object in `c`'s overlap set).
//! 6. The four neighbours are on the map.

use crate::continents::WATER;
use crate::map::TILE_CLASS_DEEP_WATER;
use crate::regions::REGION_TILES;
use crate::units::Unit;
use crate::world::{PLAYER_COUNT_MAX, World};

/// The gate's object, which the editor's test places wherever the neighbours are on the map
/// (`FUN_00638fb3`'s `param_2 == 0x167`).
const GATE: u16 = 0x167;

/// Who places, as the test reads it, gathered once for the caller's tiles: the player (none for
/// a trigger's placement), whether the player checks the tile is explored, and the area the
/// player's selection stands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placer {
    pub player: Option<u8>,
    /// The tile must be explored: a player other than the world's, and not unchecked.
    pub explores: bool,
    /// The selection's area, when the selection holds units, the caller did not pass the
    /// unchecked flag, and the area is not water.
    pub continent: Option<u16>,
}

/// Which step of the placement test refused a tile ([`World::placement_refusal`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unplaceable {
    /// The class is not in the rules.
    Unknown,
    /// The tile is off the map (step 1).
    OffMap,
    /// The tile is off the area the player's selection stands on (step 2).
    OtherArea,
    /// The player has not explored the tile (step 3).
    Unexplored,
    /// A neighbour is off the map (step 4).
    MapEdge,
    /// The class does not enter the tile's class, given (step 5).
    Ground(u8),
    /// The tile is not flat and the class does not build on elevation (step 6).
    Sloped,
    /// An object on the tile stays in the way (step 7).
    Occupied,
}

/// How far from a tile a unit whose footprint covers it may stand (`crate::sites`).
const REACH: f32 = 9.0;

impl World<'_> {
    /// The placer for `player` (none for a trigger's placement), with the caller's unchecked
    /// flag (`FUN_00638d96`'s sixth argument), which skips the area and the explored tests.
    pub fn placer(&self, player: Option<u8>, unchecked: bool) -> Placer {
        let Some(number) = player else {
            return Placer { player, explores: false, continent: None };
        };
        assert!(usize::from(number) < PLAYER_COUNT_MAX, "a player slot");
        let continent = if unchecked { None } else { self.selection_continent(number) };
        let continent = continent.filter(|area| {
            self.continents().area(*area).is_some_and(|record| record.kind != WATER)
        });
        let placer = Placer { player, explores: !unchecked && number != 0, continent };
        assert!(!unchecked || placer.continent.is_none(), "unchecked tests no area");
        placer
    }

    /// The area `player`'s selection stands on (`EESelectedGroup::GetContinent` 005f93f3): the
    /// area id under each selected unit is tallied in a `std::map` (id to count), and the pick
    /// (`FUN_005f9bea`, a `max_element` over the map's `(id, count)` pairs with their own `<`,
    /// read in the disassembly: the ids compared first, the counts only for equal ids) takes the
    /// greatest *id*, since the map's ids are distinct and ascending, however few units stand on
    /// it **[sure]**; a lone entry is taken as it is. `None` with nothing selected. Held units
    /// are not counted, which gives the original's answer whether or not its selection holds
    /// them: a held unit's tile is −10000 on both axes, which `GetUnitTileAreaId_0041e111`
    /// (unsigned against the map's sides) answers with area 0; 0 is below every other id, so
    /// it is picked only when no unit on the map is selected, and area 0 has no record, which
    /// the test passes as it passes no area ([`World::placer`]).
    pub fn selection_continent(&self, player: u8) -> Option<u16> {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let bit = 1u32 << player;
        let selected =
            self.kept_units().filter(|(_, u)| u.selected & bit != 0 && u.alive && !u.held);
        let greatest = selected.map(|(_, unit)| self.area_under(unit)).max();
        assert!(greatest.is_none_or(|area| area <= self.continents().count()), "a labelled area");
        greatest
    }

    /// The area under `unit`'s tile, its footprint's low corner (`+0x1c`, `+0x20`:
    /// `GetUnitTileAreaId_0041e111`), 0 off the map.
    pub(crate) fn area_under(&self, unit: &Unit) -> u16 {
        let side = self.map().side() as f32;
        let on = unit.x >= 0.0 && unit.y >= 0.0 && unit.x < side && unit.y < side;
        let area = if on { self.area_at(self.anchor(unit)) } else { 0 };
        assert!(area <= self.continents().count(), "a labelled area");
        area
    }

    /// The placement test (`FUN_00638d96` with no unit) for an object of `class` on `tile` by
    /// `placer`; with `ordered` (a Build command's) any unit able to move counts as moving
    /// aside (`crate::sites::World::obstacle`).
    pub fn can_place(&self, placer: &Placer, class: u16, tile: (i32, i32), ordered: bool) -> bool {
        let refusal = self.placement_refusal(placer, class, tile, ordered);
        assert!(tile.0 >= 0 || refusal.is_some(), "a tile off the map is refused");
        assert!(tile.1 >= 0 || refusal.is_some(), "a tile off the map is refused");
        refusal.is_none()
    }

    /// The placement test's steps in order (`FUN_00638d96`), stopping at the first that fails:
    /// which one, or `None` when the object may stand there. [`World::can_place`] is this
    /// answer as a flag; the reason is the scripted runner's, for its log.
    pub fn placement_refusal(
        &self,
        placer: &Placer,
        class: u16,
        (x, y): (i32, i32),
        ordered: bool,
    ) -> Option<Unplaceable> {
        let Some(kind) = self.rules.classes.get(usize::from(class)).filter(|c| c.present) else {
            return Some(Unplaceable::Unknown);
        };
        let Some(tile) = self.map_tile((x, y)) else { return Some(Unplaceable::OffMap) };
        let (ux, uy) = (x.unsigned_abs(), y.unsigned_abs());
        if !kind.passes[usize::from(TILE_CLASS_DEEP_WATER)]
            && placer.continent.is_some_and(|area| area != self.area_at((ux, uy)))
        {
            return Some(Unplaceable::OtherArea);
        }
        if let Some(player) = placer.player.filter(|_| placer.explores) {
            if !self.explored(player, (ux, uy)) {
                return Some(Unplaceable::Unexplored);
            }
        }
        let neighbours = [(x + 1, y), (x - 1, y), (x, y - 1), (x, y + 1)];
        if !neighbours.iter().all(|n| self.map_tile(*n).is_some()) {
            return Some(Unplaceable::MapEdge);
        }
        if !kind.passes[usize::from(tile.class)] {
            return Some(Unplaceable::Ground(tile.class));
        }
        if !kind.build_on_elevation && !self.map().tile_flat(ux, uy) {
            return Some(Unplaceable::Sloped);
        }
        assert!(x >= 0 && y >= 0, "a tile of the map");
        assert!(!placer.explores || placer.player.is_some_and(|p| p != 0), "a player explores");
        self.blocked_for(placer.player, class, (ux, uy), ordered).then_some(Unplaceable::Occupied)
    }

    /// `CanPlaceBuildingOnRect_0062e940`: the test on each tile of the `width` by `height`
    /// rectangle at `corner`, x outer and y inner, stopping at the first that fails.
    pub fn can_place_rect(
        &self,
        placer: &Placer,
        class: u16,
        corner: (i32, i32),
        (width, height): (i32, i32),
    ) -> bool {
        assert!((0..=32).contains(&width) && (0..=32).contains(&height), "a footprint");
        for x in corner.0..corner.0 + width {
            for y in corner.1..corner.1 + height {
                if !self.can_place(placer, class, (x, y), false) {
                    return false;
                }
            }
        }
        assert!(width >= 0 && height >= 0, "an empty rectangle passes");
        true
    }

    /// The scenario editor's placement test (`FUN_00638fb3`, the module's second list) for
    /// `class` placed by `player` on `tile`, the new unit standing at `point`.
    pub fn editor_can_place(
        &self,
        player: u8,
        class: u16,
        (x, y): (i32, i32),
        point: (f32, f32),
    ) -> bool {
        let Some(kind) = self.rules.classes.get(usize::from(class)).filter(|c| c.present) else {
            return false;
        };
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        if class != GATE {
            let Some(tile) = self.map_tile((x, y)) else { return false };
            let (ux, uy) = (x.unsigned_abs(), y.unsigned_abs());
            if !kind.passes[usize::from(tile.class)]
                || (!kind.build_on_elevation && !self.map().tile_flat(ux, uy))
            {
                return false;
            }
            let at = (u16::try_from(ux).expect("a map tile"), u16::try_from(uy).expect("a tile"));
            if self.tile_blocked(at, (player, class), false) {
                return false;
            }
            let complex = crate::units::is_complex(kind, class);
            let overlaps = kind.tile_size < 2 && !crate::units::is_building(kind) && complex;
            if overlaps && !self.clear_of_overlaps(class, point, (ux, uy)) {
                return false;
            }
        }
        let neighbours = [(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)];
        let placed = neighbours.iter().all(|n| self.map_tile(*n).is_some());
        assert!(!placed || class == GATE || self.map_tile((x, y)).is_some(), "on the map");
        placed
    }

    /// `FUN_006391b8`: no unit listed in the region cells round `tile`'s overlaps a unit of
    /// `class` standing at `point`: each is farther than half the two inner collision spheres
    /// (`class+0x474`), or of an object in `class`'s overlap set (`class+0x59c`). The distance
    /// is `GE3DPoint::DistanceTo` (import `0x8233f4`, ECX the ghost's point) between the ghost's
    /// point and the unit's position (its slot 23, `vtable+0x5c`, the body's `+0x13c`, `+0x14c`,
    /// `+0x15c`), so heights count: a unit's [`Unit::z`] against the ghost's, which for the
    /// classes this test is asked for is the point picked on the ground under the cursor
    /// (`FUN_005f4dda` keeps `PickMapPointAtScreen_0066326e`'s point for a class one tile wide
    /// that is no building and is complex), the ground's height at `point` here.
    fn clear_of_overlaps(&self, class: u16, point: (f32, f32), tile: (u32, u32)) -> bool {
        let kind = &self.rules.classes[usize::from(class)];
        let cells = |at: u32| {
            let cell = i32::try_from(at).expect("a map tile") / REGION_TILES;
            (cell - 1)..=(cell + 1)
        };
        let (columns, rows) = (cells(tile.0), cells(tile.1));
        #[allow(clippy::cast_precision_loss, reason = "small maps")]
        let low = |cells: &core::ops::RangeInclusive<i32>| (*cells.start() * REGION_TILES) as f32;
        #[allow(clippy::cast_precision_loss, reason = "small maps")]
        let high =
            |cells: &core::ops::RangeInclusive<i32>| ((cells.end() + 1) * REGION_TILES) as f32;
        let rectangle = (
            (low(&columns) - REACH, low(&rows) - REACH),
            (high(&columns) + REACH, high(&rows) + REACH),
        );
        let mut clear = true;
        let height = self.map().height_at(point.0, point.1).unwrap_or(0.0);
        self.each_near(rectangle, &mut |index, unit: &Unit| {
            let anchor = self.hot[crate::map::index(index)].tile;
            if !clear || unit.regioned == 0 || anchor == crate::contacts::END {
                return;
            }
            let (along_x, along_y) = self.footprint_cells(index);
            let listed = |(low, high): (i32, i32), range: &core::ops::RangeInclusive<i32>| {
                low <= *range.end() && high >= *range.start()
            };
            if !listed(along_x, &columns) || !listed(along_y, &rows) {
                return;
            }
            let other = &self.rules.classes[usize::from(unit.class)];
            let (dx, dy) =
                (f64::from(unit.x) - f64::from(point.0), f64::from(unit.y) - f64::from(point.1));
            let dz = f64::from(unit.z) - f64::from(height);
            let distance = rts_engine::scalar::sqrt_double(dx * dx + dy * dy + dz * dz);
            let half = (f64::from(kind.inner_collision_sphere)
                + f64::from(other.inner_collision_sphere))
                * 0.5;
            let excepted =
                kind.overlap_set > 0 && self.rules.catalog.in_set(kind.overlap_set, unit.class);
            clear = half < distance || excepted;
        });
        assert!(tile.0 < 1 << 16 && tile.1 < 1 << 16, "a map tile");
        assert!(kind.present, "a class of the rules");
        clear
    }

    /// Whether an object that stays (`FUN_0062e5d2`'s 2) covers `tile` for an object of
    /// `class` placed by `player`. With no player every object not ruled out
    /// (`World::never_in_the_way`) stays.
    fn blocked_for(&self, player: Option<u8>, class: u16, tile: (u32, u32), ordered: bool) -> bool {
        let x = u16::try_from(tile.0).expect("a tile of a map at most 512 wide");
        let y = u16::try_from(tile.1).expect("a tile of a map at most 512 wide");
        if let Some(player) = player {
            return self.tile_blocked((x, y), (player, class), ordered);
        }
        let mut blocked = false;
        let center = (f32::from(x) + 0.5, f32::from(y) + 0.5);
        self.each_near(crate::lookup::around(center, REACH), &mut |_, unit: &Unit| {
            if blocked || !unit.x.is_finite() || !unit.y.is_finite() {
                return;
            }
            let size = self.class_of(unit).tile_size.clamp(1, 16);
            let (low_x, low_y) = unit.corner(size);
            let covers =
                (low_x..low_x + size).contains(&tile.0) && (low_y..low_y + size).contains(&tile.1);
            blocked = covers && !self.never_in_the_way(unit, class);
        });
        assert!(player.is_none(), "the world's own test is above");
        blocked
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::world::tests::Fixture;

    /// The test on the fixture's open grass: a citizen's tile is placeable for no player and
    /// refused under a town center for every placer; a tile not explored is refused to player
    /// 1 until whole-map sight, and never to the world or with the unchecked flag; a map edge
    /// tile, whose neighbour is off the map, is refused. Two runs agree.
    #[test]
    fn the_test_reads_the_tile_its_neighbours_and_the_player() {
        let run = || {
            let mut fixture = Fixture::new();
            let mut world = fixture.world(7);
            world.spawn(0, 4, 7.5, 6.5, None).unwrap();
            let none = world.placer(None, false);
            let gaia = world.placer(Some(0), false);
            assert!(world.can_place(&none, 3, (3, 3), false), "open ground");
            assert!(!world.can_place(&none, 3, (6, 5), false), "under the town center");
            assert!(!world.can_place(&gaia, 3, (6, 5), false), "the world's too");
            assert!(!world.can_place(&none, 3, (0, 3), false), "a neighbour off the map");
            let side = i32::try_from(world.map().side()).unwrap();
            assert!(!world.can_place(&none, 3, (side - 1, 3), false), "the far edge");
            let one = world.placer(Some(1), false);
            let explored = world.explored(1, (4, 8));
            assert_eq!(world.can_place(&one, 3, (4, 8), false), explored);
            assert!(world.can_place(&world.placer(Some(1), true), 3, (4, 8), false));
            world.set_sees_all(1, true);
            assert!(world.can_place(&world.placer(Some(1), false), 3, (4, 8), false));
            assert!(world.can_place_rect(&none, 3, (4, 3), (2, 2)), "a clear square");
            assert!(!world.can_place_rect(&none, 3, (5, 4), (3, 3)), "the town center's");
            world.step();
            world.checksum()
        };
        assert_eq!(run(), run(), "two runs agree");
    }

    /// A player with a selected citizen places a land class only on the citizen's area: the
    /// whole fixture map is one area, so the test passes there; with nothing selected the
    /// placer has no area. The selection's area is the greatest id under its units, not the
    /// most common (`FUN_005f9bea`'s `max_element` over the tally's `(id, count)` pairs).
    #[test]
    fn a_selection_ties_land_placement_to_its_area() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(7);
        world.set_sees_all(1, true);
        assert_eq!(world.placer(Some(1), false).continent, None, "nothing selected");
        let citizen = world.spawn(1, 2, 3.5, 5.5, None).unwrap();
        world.order_select(1, citizen, true);
        let area = world.area_at((3, 5));
        assert_eq!(world.selection_continent(1), Some(area).filter(|a| *a != 0));
        let placer = world.placer(Some(1), false);
        assert!(placer.continent.is_none() || placer.continent == Some(area));
        assert!(world.can_place(&placer, 3, (5, 8), false), "the same area");
        assert_eq!(world.placer(Some(1), true).continent, None, "unchecked");
    }

    /// Across a channel (tiles x 5 and 6 under water) the selection's area is the greater of
    /// the two land areas' ids even with three units on the other and one on it.
    #[test]
    fn a_selection_takes_the_greatest_area_id() {
        let mut fixture = Fixture::new();
        fixture.shape(|x, _| if (5..=7).contains(&x) { -2.0 } else { 1.0 });
        let mut world = fixture.world(7);
        let (west, east) = (world.area_at((3, 6)), world.area_at((9, 6)));
        assert!(west != 0 && east != 0 && west != east, "two land areas: {west}, {east}");
        let (few, many) = if west > east { (3.5, 9.5) } else { (9.5, 3.5) };
        let mut ids = std::vec::Vec::new();
        for y in [5.5, 6.5, 7.5] {
            ids.push(world.spawn(1, 2, many, y, None).unwrap());
        }
        ids.push(world.spawn(1, 2, few, 6.5, None).unwrap());
        for id in ids {
            world.order_select(1, id, true);
        }
        assert_eq!(world.selection_continent(1), Some(west.max(east)), "the greatest id");
    }

    /// The editor's overlap test measures in three dimensions (`FUN_006391b8`'s
    /// `GE3DPoint::DistanceTo`): a citizen standing at the ghost's point refuses it, and the
    /// same citizen raised by more than the two collision spheres' half sum does not.
    #[test]
    fn the_editors_overlap_counts_heights() {
        let mut fixture = Fixture::new();
        fixture.classes[2].inner_collision_sphere = 0.5;
        let mut world = fixture.world(7);
        let id = world.spawn(1, 2, 3.5, 3.5, None).unwrap();
        assert!(!world.editor_can_place(1, 2, (3, 3), (3.5, 3.5)), "on the citizen");
        let index = world.index_of(id).expect("a unit");
        world.units[crate::map::index(index)].z = 0.4;
        assert!(!world.editor_can_place(1, 2, (3, 3), (3.5, 3.5)), "within the half sum");
        world.units[crate::map::index(index)].z = 0.6;
        assert!(world.editor_can_place(1, 2, (3, 3), (3.5, 3.5)), "above it");
    }

    /// The editor's test: a citizen (complex, not a building, tile size 1) is refused where a
    /// citizen already stands at the same point and allowed four tiles off; a town center's
    /// tile refuses every class; an edge tile, whose neighbour is off the map, is refused.
    /// Two runs agree.
    #[test]
    fn the_editors_test_keeps_units_apart() {
        let run = || {
            let mut fixture = Fixture::new();
            let mut world = fixture.world(7);
            world.spawn(1, 2, 3.5, 3.5, None).unwrap();
            world.spawn(0, 4, 7.5, 6.5, None).unwrap();
            let citizen = &world.rules.classes[2];
            let checks = crate::units::is_complex(citizen, 2)
                && !crate::units::is_building(citizen)
                && citizen.tile_size < 2
                && citizen.inner_collision_sphere > 0.0;
            if checks {
                assert!(!world.editor_can_place(1, 2, (3, 3), (3.5, 3.5)), "on the citizen");
            }
            assert!(world.editor_can_place(1, 2, (2, 7), (2.5, 7.5)), "four tiles off");
            assert!(!world.editor_can_place(1, 3, (6, 5), (6.5, 5.5)), "the town center's");
            assert!(!world.editor_can_place(1, 3, (0, 5), (0.5, 5.5)), "a neighbour off the map");
            world.step();
            world.checksum()
        };
        assert_eq!(run(), run(), "two runs agree");
    }
}

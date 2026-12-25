//! The units a building pushes off its footprint when it is gained (`notes/players.md` 9.10):
//! `ClearUnitsFromBuildingFootprint_0055b4ad`, which `EEPlayer::OnUnitGained` (00555ce7) runs
//! for every unit its player gains, as `SetConstructionFinished_005eff65` finishes it. Read with
//! the disassembly (0055b4ad to 0055b8b8) **[sure unless marked]**.
//!
//! **Who.** Nothing, for a class of unit set 76, "Units that aren't evicted" (the volcano 366,
//! 42 and 359; `UnitSetContains_004a7618`). Otherwise the units on the footprint's tiles
//! (`EEGetUnitsInRectangle` 0063617e over the corner `+0x1c, +0x20` to the corner plus the
//! class's size `+0x58c` less one): the tiles are listed x outer and y inner and read from the
//! last back, each tile's objects newest first (`CollectUnitsOnTiles_00635861`); once a unit
//! wider than a tile is among them, as the building itself always is, the list is sorted by
//! unit id, HIGHEST first, and made unique (`VectorSortUniqueErase_Ptr4_0063964f`, whose every
//! comparison of `+0x24` is the reverse of the region searches' 00411bd1: `ja` at 0063c871,
//! `jbe` over the move at 0063c97b and 0063ca6a). So of two citizens on a footprint with one free tile beside it
//! the newer gets the tile and the older stays inside. Each complex unit other than the building
//! with hit points whose unit class may be moved off (`CanBeMovedOffFootprint_0062a829`: 4 to 8,
//! 13 to 18, 21 to 23, 26 to 28 and from 30, and a resource whose class moves, `+0x430` not 0)
//! is moved.
//!
//! **A walking unit** (a waypoint left, `+0x8c`) drops waypoints from the front
//! (`PopReachedWaypoint` 005edcf4, which also zeroes `+0x248`), always the first, until the
//! front one lies outside the footprint's rectangle (`GERectangle::Contains`, inclusive, from
//! the corner to the corner plus the size less one, so the last row and column's centres are
//! outside); the unit is put on that waypoint, its height with it
//! (`GETransformation::SetPosition`, then `CommitTransformation_005f043b`), and walks on. With
//! none left it is moved as a standing one.
//!
//! **A standing unit**: the ring round the footprint (`EEGetBlockRing` 00630c57 with its wall
//! test, `World::ring`) is sorted (`StdSort_Stride8_004ae039`, the library sort) by squared
//! distance to the footprint's tile `(x + size − 1, y)`, nearest first. Then every ring tile in
//! that order that is on the map, has no object on it (the tile's list `+8` empty) and that the
//! unit may stand on (`IsTilePassableForUnit_0062c7c8`) takes the unit: put on its centre with
//! the ground's height, a flier's too, which climbs again only as it next flies, committed,
//! stopped (`StopMoving` 005e9770) and set Idle
//! (`SetAction(5000)` and class slot 29). The loop does not stop at the first (0055b885 goes
//! back to the next tile), so the unit ends on the last such tile, the farthest, having stood
//! on each before.
//!
//! **The port** calls it where the gained unit is a finished site (`World::finish_construction`)
//! and each of its runway pieces (`World::finish_parts`), and through `World::gain_finished` for
//! the other callers of `SetConstructionFinished(1, ..)` with a building made finished in play:
//! a trigger's created units, the editor's placement and walls, a unit built anew for a new
//! owner or class when the old one was finished, the hurricane's storm, and the random map's
//! start. A trigger's attribute 16 (the finished byte, `SetConstructionFinished(1, 1, 1)` at
//! 005b8deb) moves the units off as well (`World::set_construction_finished`). **[port]** One in the
//! death family is not set Idle (the original's `SetAction` refuses, then enters the action it keeps).

use crate::units::Unit;
use crate::world::World;

/// Unit set 76, "Units that aren't evicted" (`dbunitset`): a gained unit of it moves nobody.
const NOT_EVICTED_SET: i32 = 76;
/// The units a footprint lists at most: the grid query's own bound (`crate::lookup`).
const LISTED_MAX: usize = crate::lookup::TILE_UNITS_MAX;
/// The widest footprint.
const SIZE_MAX: i32 = 16;
/// The longest chain `SetConstructionFinished`'s walk follows: an Airport and its three runway
/// pieces, with room to spare.
const CHAIN_MAX: u32 = 8;

const _: () = assert!(LISTED_MAX >= 256, "a sixteen-tile square, a unit a tile");

/// Whether units of `class` may be moved off a footprint (`CanBeMovedOffFootprint_0062a829`,
/// read with the disassembly at 0062a829): by unit class (`+0x4b4`), a resource only when its
/// class moves (`+0x430` not 0.0, `DAT_00824e64`). The hit points are the caller's.
pub(crate) fn movable_class(unit_class: i32, velocity: f32) -> bool {
    let movable = match unit_class {
        1 => velocity != 0.0,
        4..=8 | 13..=18 | 21..=23 | 26..=28 => true,
        30.. => true,
        _ => false,
    };
    assert!(!movable || unit_class >= 1, "never an ambient object or a negative class");
    assert!(!movable || ![2, 3, 19, 20, 24, 25, 29].contains(&unit_class), "never these");
    movable
}

impl World<'_> {
    /// `SetConstructionFinished_005eff65(1, _, _)` on unit `id`, a unit made or rebuilt
    /// finished in play: a building's `InitializeUnit` (0060135e, 00601eec) left it unfinished,
    /// so the call reaches its owner's `OnUnitGained` (00555ce7), which evicts the units on its
    /// footprint; then the walk goes down its chain (`+0x1d0`, an Airport's runway pieces), each
    /// building part gained the same way. Anything else was made finished (`Reset` 005ecd26)
    /// and the call changes nothing. The callers (`notes/players.md` 9.10): a trigger's created
    /// units (`CreateObjectUnits_005acd49`), the hurricane's storm (`SpawnStormUnit_004aad83`),
    /// the editor's placement (`EESEAPlaceUnit::Execute`
    /// 005994ef) and walls (`EEBuildWall_00629ddb`), a unit built anew for an owner or a class
    /// (`ReplaceUnitForNewOwner_0062f2e5`, only when the old one was finished), and the random
    /// map's start (`PlaceStartingUnitsAndWalls_0066b921`, `PlaceWall_0066c8ea`). Returns how
    /// many units were moved.
    pub fn gain_finished(&mut self, id: u32) -> u32 {
        let Some(head) = self.index_of(id) else { return 0 };
        let mut moved = 0u32;
        let mut at = Some(head);
        for _ in 0..CHAIN_MAX {
            let Some(index) = at else { break };
            let unit = self.units[crate::map::index(index)];
            if unit.alive && !unit.foundation && crate::units::is_building(self.class_of(&unit)) {
                // A wonder is registered first (`RegisterGainedUnit_0055542d`).
                self.register_wonder(index);
                moved += self.evict_from_footprint(index);
                // Then it joins its owner's towns (`OnUnitGained`, `crate::town_patrols`).
                self.town_gained(index);
                // The sectors under it are queued (`crate::subsectors`).
                self.gain_queues_sectors(index);
                // And counts toward keeping its owner in (`crate::keep_alive`).
                self.keeper_gained(index);
                // Then a computer player's own part of the gain (004306ed).
                self.centers_gained_in_play(index);
            }
            at = self.chain_next(index);
        }
        assert!(at.is_none(), "an airport's chain ends within the walk");
        assert!(self.units[crate::map::index(head)].id == id, "the unit stays itself");
        moved
    }

    /// The gain of a carrier the class factory just made, at `index`; nothing for any other
    /// unit. `EEUCNavalBuilding::InitializeUnit` (00606c1e) runs the buildings' (0060135e), which
    /// leaves it unfinished, and then finishes it (`SetConstructionFinished_005eff65(1, 0, 1)`
    /// at 00606c31), so its owner's `OnUnitGained` (00555ce7) moves the units off its tile the
    /// moment it is made, whatever made it. The rest of the gain is a building's (class slot 21,
    /// which a carrier answers no), and passes it by. Returns how many units were moved.
    ///
    /// A carrier made anew for another owner or class moves the one it replaces too, which still
    /// stands on the tile (`ReplaceUnitForNewOwner_0062f2e5`), and then copies its place
    /// (`EEComplexUnit::CopyFrom` 005e980b): [`World::carrier_rebuilt`] in a slot kept.
    pub(crate) fn carrier_gained(&mut self, index: u32) -> u32 {
        assert!(index < self.unit_count, "a unit of the table");
        let unit = self.units[crate::map::index(index)];
        if self.class_of(&unit).unit_class != crate::units::NAVAL_BUILDING_CLASS {
            return 0;
        }
        assert!(!unit.foundation, "no site is laid for a ship");
        self.evict_from_footprint(index)
    }

    /// [`World::carrier_gained`] for a carrier rebuilt in its own slot, at `index`, its owner
    /// the new one's already and its id still the old one's: the unit in the slot stands for the
    /// old carrier, which is moved with whatever else is on its tile, in the tile's order, and
    /// whose new place the new one copies. Its sight is not laid when this is called, nor after.
    /// Nothing for any other unit. Returns how many units were moved.
    pub(crate) fn carrier_rebuilt(&mut self, index: u32) -> u32 {
        let unit = self.units[crate::map::index(index)];
        assert!(unit.alive, "a living unit is rebuilt");
        if self.class_of(&unit).unit_class != crate::units::NAVAL_BUILDING_CLASS || unit.held {
            return 0;
        }
        // It is moved as its old owner's.
        let owner = u8::try_from(unit.id >> 24).expect("a player slot");
        self.units[crate::map::index(index)].owner = owner;
        self.sight(index, true);
        let moved = self.evict_standing(index, true);
        self.sight(index, false);
        self.units[crate::map::index(index)].owner = unit.owner;
        let stood = self.units[crate::map::index(index)];
        if (stood.x, stood.y) != (unit.x, unit.y) {
            // The new one is made on the old one's first tile.
            (self.unit_mut(index).x, self.unit_mut(index).y) = (unit.x, unit.y);
            self.moved(index);
            self.stands_apart(index, (stood.x, stood.y));
        }
        assert_eq!(self.units[crate::map::index(index)].id, unit.id, "not yet the new one's id");
        moved
    }

    /// Carrier `index`, just made, takes the place `point` of the one it replaces and keeps the
    /// tile it was made on: `CopyFrom` (005e980b) copies the transformation alone, never the
    /// tile (`+0x1c`, `+0x20`), which the carrier's next step sets by its place
    /// (`CommitTransformation_005f043b`). Until then it is listed, sees and is counted in the
    /// checksum there: NeoEE's battles of carriers and priests 3 and 7, ticks 819 and 1,371.
    pub(crate) fn stands_apart(&mut self, index: u32, point: (f32, f32)) {
        let (x, y) = self.units[crate::map::index(index)].tile();
        let narrow = |v: u32| u16::try_from(v).expect("a map's tiles");
        let unit = self.unit_mut(index);
        (unit.x, unit.y) = point;
        unit.off_map = Some((narrow(x), narrow(y)));
        self.moved(index);
        assert_eq!(self.units[crate::map::index(index)].tile(), (x, y), "the tile it was made on");
        assert!(point.0 >= 0.0 && point.1 >= 0.0, "a place on the map");
    }

    /// `ClearUnitsFromBuildingFootprint_0055b4ad` for the gained unit at `index`: every unit
    /// on its footprint that may be moved is put beside it or on its way on. Returns how many
    /// units were moved.
    pub(crate) fn evict_from_footprint(&mut self, index: u32) -> u32 {
        assert!(index < self.unit_count, "a unit of the table");
        let moved = self.evict_standing(index, false);
        assert!(moved <= self.unit_count, "each unit once at most");
        moved
    }

    /// [`World::evict_from_footprint`], the unit at `index` moved too when it stands for the one
    /// it replaces, `itself`.
    fn evict_standing(&mut self, index: u32, itself: bool) -> u32 {
        let building = self.units[crate::map::index(index)];
        if self.rules.catalog.in_set(NOT_EVICTED_SET, building.class) || building.held {
            return 0;
        }
        let ((x, y), size) = self.footprint(&building);
        let mut listed = crate::lookup::tile_units();
        let count = self.footprint_units(((x, y), size), &mut listed);
        let mut moved = 0u32;
        for &at in &listed[..count] {
            if at == index && !itself || !self.evictable(&self.units[crate::map::index(at)]) {
                continue;
            }
            let walking = self.units[crate::map::index(at)].waypoints_left() > 0;
            if walking && self.walk_off(at, ((x, y), size)) {
                moved += 1;
                continue;
            }
            moved += u32::from(self.step_beside(at, ((x, y), size), false));
        }
        assert!(moved as usize <= count, "each unit once at most");
        assert!(self.units[crate::map::index(index)].id == building.id, "the building stays");
        moved
    }

    /// `MoveUnitsOffFootprint_004ad368`, run as a volcano rises (`FUN_004ad9c5`, after the
    /// volcano object is made): the units on the `size`-square centred on `tile` (from
    /// `tile − size / 2`, the size the volcano object's class `+0x58c`) are moved off it as a
    /// gained building moves them ([`World::evict_from_footprint`]: a walking unit to its first
    /// waypoint off the square, a standing one through the square's ring with its wall test,
    /// `EEGetSquareBlockRing` 00630de5 with 0), but that a standing flier keeps aloft
    /// ([`World::step_beside`]'s `aloft`). Its loop asks no hit points, but
    /// `CanBeMovedOffFootprint_0062a829`, which it calls at 004ad48c, does first of all
    /// (`+0x3c`, `jle` at 0062a834), so a body on the square stays there. Returns how many units
    /// were moved.
    pub(crate) fn clear_volcano_footprint(&mut self, tile: (i32, i32), size: i32) -> u32 {
        assert!((1..=SIZE_MAX).contains(&size), "a bounded footprint");
        let corner = (tile.0 - size / 2, tile.1 - size / 2);
        let mut listed = crate::lookup::tile_units();
        let count = self.footprint_units((corner, size), &mut listed);
        let mut moved = 0u32;
        for &at in &listed[..count] {
            let unit = self.units[crate::map::index(at)];
            if !self.evictable(&unit) {
                continue;
            }
            if unit.waypoints_left() > 0 && self.walk_off(at, (corner, size)) {
                moved += 1;
                continue;
            }
            moved += u32::from(self.step_beside(at, (corner, size), true));
        }
        assert!(moved as usize <= count, "each unit once at most");
        assert!(corner.0 + size > tile.0, "around the tile");
        assert!(corner.1 + size > tile.1, "around the tile");
        moved
    }

    /// The units `EEGetUnitsInRectangle` (0063617e) lists for the footprint: its tiles x
    /// outer and y inner, read from the last back, each tile's list newest first; sorted by
    /// unit id, highest first, and made unique when one is wider than a tile
    /// (`VectorSortUniqueErase_Ptr4_0063964f`). Returns how many were written.
    fn footprint_units(
        &self,
        ((x, y), size): ((i32, i32), i32),
        listed: &mut [u32; LISTED_MAX],
    ) -> usize {
        assert!((1..=SIZE_MAX).contains(&size), "a footprint");
        let mut count = 0usize;
        let mut wide = false;
        let mut on_tile = crate::lookup::tile_units();
        for column in (x..x + size).rev() {
            for row in (y..y + size).rev() {
                let (Ok(column), Ok(row)) = (u32::try_from(column), u32::try_from(row)) else {
                    continue;
                };
                if self.map().tile(column, row).is_none() {
                    continue;
                }
                let found = self.listed_on((column, row), &mut on_tile);
                // One replaced this tick is on the list too, dead: never moved, but as wide.
                wide |=
                    self.replaced_on((column, row)).any(|old| self.class_of(&old).tile_size >= 2);
                for &at in &on_tile[..found] {
                    wide |= self.class_of(&self.units[crate::map::index(at)]).tile_size >= 2;
                    crate::room::push("units on a footprint", listed, &mut count, at);
                }
            }
        }
        if wide {
            count = crate::regions::sort_by_id(self.units, &mut listed[..count]);
            listed[..count].reverse();
        }
        assert!(count <= LISTED_MAX, "a bounded list");
        assert!(!wide || listed[..count].windows(2).all(|w| w[0] != w[1]), "unique when sorted");
        count
    }

    /// Whether `unit` is moved off a footprint: a living complex unit in the world with hit
    /// points whose class may be moved (`CanBeMovedOffFootprint_0062a829`).
    fn evictable(&self, unit: &Unit) -> bool {
        let class = self.class_of(unit);
        let velocity = self.rules.classes[usize::from(unit.class)].maximum_velocity;
        let evictable = unit.alive
            && unit.hit_points > 0
            && !unit.held
            && crate::units::is_complex(class, unit.class)
            && movable_class(class.unit_class, velocity);
        assert!(!evictable || unit.hit_points > 0, "with hit points");
        assert!(!evictable || !unit.held, "only units in the world");
        evictable
    }

    /// A walking unit's waypoints are dropped from the front, the first always, until the
    /// front one lies outside the footprint's rectangle, and the unit is put there. Returns
    /// false, with every waypoint dropped, when none lies outside.
    fn walk_off(&mut self, index: u32, ((x, y), size): ((i32, i32), i32)) -> bool {
        #[allow(clippy::cast_precision_loss, reason = "tiles of a map under 512")]
        let (low, high) = ((x as f32, y as f32), ((x + size - 1) as f32, (y + size - 1) as f32));
        let inside =
            |(px, py): (f32, f32)| px >= low.0 && px <= high.0 && py >= low.1 && py <= high.1;
        for _ in 0..crate::paths::PATH_TILES {
            if self.units[crate::map::index(index)].waypoints_left() == 0 {
                return false;
            }
            self.next_waypoint(index);
            let unit = &self.units[crate::map::index(index)];
            if unit.waypoints_left() == 0 {
                return false;
            }
            let point = unit.waypoint_point(usize::from(unit.waypoint_next));
            if !inside(point) {
                let height = unit.waypoint_heights[usize::from(unit.waypoint_next)];
                self.put_at(index, point, Some(height));
                assert!(!inside(point), "outside the footprint");
                return true;
            }
        }
        assert!(self.units[crate::map::index(index)].waypoints_left() == 0, "all dropped");
        false
    }

    /// A standing unit tries every tile of the footprint's ring, nearest the corner
    /// `(x + size − 1, y)` first, and is put, stopped and set Idle on each free one it may
    /// stand on, so it ends on the last. A building's gain puts a flier at the ground's height
    /// as it does the rest (0055b83b); a volcano, `aloft`, puts one of a flying class
    /// (`class+0x5d4 & 1`) at its cruise altitude toward the tile (its class's slot 9,
    /// 004ad6ea to 004ad725), its own height the point's **[sure: a fair game of epoch 12, a Sea
    /// King evicted at tick 7,768]**. A tile is free when its list is empty, so one a unit
    /// replaced this tick still lies on is not ([`World::replaced_on`]). Returns whether it moved.
    fn step_beside(&mut self, index: u32, ((x, y), size): ((i32, i32), i32), aloft: bool) -> bool {
        let mut ring = crate::behavior::places::Ring::new();
        self.ring((x, y), size, true, &mut ring);
        let mut tiles = [(0i32, 0i32); crate::behavior::places::RING_TILES_MAX];
        let count = ring.tiles().len();
        tiles[..count].copy_from_slice(ring.tiles());
        let reference = (x + size - 1, y);
        let distance = |(tx, ty): &(i32, i32)| {
            let (dx, dy) = (i64::from(*tx - reference.0), i64::from(*ty - reference.1));
            dx * dx + dy * dy
        };
        crate::stl_sort::sort(&mut tiles[..count], &|a, b| distance(a) < distance(b));
        let mut on_tile = crate::lookup::tile_units();
        let mut moved = false;
        for &(tx, ty) in &tiles[..count] {
            let (Ok(tx), Ok(ty)) = (u32::try_from(tx), u32::try_from(ty)) else { continue };
            if self.map().tile(tx, ty).is_none()
                || self.listed_on((tx, ty), &mut on_tile) > 0
                || self.apart_on((tx, ty)) > 0
                || self.replaced_on((tx, ty)).next().is_some()
            {
                continue;
            }
            let unit = self.units[crate::map::index(index)];
            if !self.may_stand(&unit, (tx, ty)) {
                continue;
            }
            #[allow(clippy::cast_precision_loss, reason = "a tile of the map")]
            let point = (tx as f32 + 0.5, ty as f32 + 0.5);
            let height = aloft.then(|| self.altitude_toward(&unit, point)).flatten();
            self.put_at(index, point, height);
            self.stop(index);
            let current = self.units[crate::map::index(index)].action;
            assert_eq!(self.units[crate::map::index(index)].waypoints_left(), 0, "stopped");
            // Idle's entry may take up the unit's goal again and route it at once (an order to
            // move enters PrepareToMove, 8000), as `SetAction(5000)` does in the original, so
            // the unit may leave the last tile with waypoints.
            if self.scripted(index) && !crate::death::FAMILY.contains(&current) {
                self.enter(index, crate::behavior::action::IDLE);
            }
            moved = true;
        }
        assert!(count <= crate::behavior::places::RING_TILES_MAX, "a bounded ring");
        assert!(!moved || count > 0, "a tile to move to");
        moved
    }

    /// The altitude a flier takes toward `point` at its own height (class slot 9,
    /// `GetAltitudeAt`), `None` for a unit that does not fly.
    fn altitude_toward(&self, unit: &Unit, point: (f32, f32)) -> Option<f32> {
        let kind = self.class_of(unit).unit_class;
        if !crate::flight::flies(kind) {
            return None;
        }
        let point = (point.0, point.1, unit.z);
        let altitude = if crate::physics::airborne(kind) {
            self.airplane_altitude(unit, point, crate::flight_order::stored(unit.bank))
        } else {
            self.hover_altitude(unit, point)
        };
        assert!(altitude.is_finite(), "a height");
        assert!(!unit.held, "in the world");
        Some(altitude)
    }

    /// Unit `index` is put at `point` and committed (`GETransformation::SetPosition`,
    /// `CommitTransformation_005f043b`): its sight leaves its old tile and is laid on the new,
    /// and it is listed there. It stands at `height`, the ground's without one: a land unit too
    /// stays at the height it was given, a waypoint's 0 often, until it steps. An archer after a
    /// soldier put on his next waypoint so led to the soldier's own place, his path's start
    /// where he stood; from the ground's height, a hair off 0, the lead point (0062c963) had a
    /// direction to his path and lay 15 tiles off (game 6109, tick 4,346).
    pub(crate) fn put_at(&mut self, index: u32, point: (f32, f32), height: Option<f32>) {
        let side = self.map().side();
        #[allow(clippy::cast_precision_loss, reason = "a map under 512 tiles")]
        let on = point.0 >= 0.0 && point.1 >= 0.0 && point.0 < side as f32 && point.1 < side as f32;
        assert!(on, "a point on the map");
        self.sight(index, false);
        // Only the position is written: it keeps the tilt it stood with until it steps.
        let before = self.units[crate::map::index(index)];
        let tilt = (crate::models::leans(self.class_of(&before)) != (false, false))
            .then(|| self.land_tilt(&before));
        let height = height.or_else(|| self.map().height_at(point.0, point.1)).unwrap_or(before.z);
        assert!(height.is_finite(), "a height");
        let unit = &mut self.units[crate::map::index(index)];
        (unit.x, unit.y, unit.z) = (point.0, point.1, height);
        unit.held_tilt = tilt.or(before.held_tilt);
        unit.off_map = None;
        self.moved(index);
        // `World::moved` sets a land unit on the ground.
        self.units[crate::map::index(index)].z = height;
        self.sight(index, true);
        // The commit takes an airplane's or bird's cruise altitude afresh on a new tile too, with
        // a waypoint left (005f043b's end); a helicopter's `World::moved` has taken.
        let put = self.units[crate::map::index(index)];
        let flies = crate::physics::airborne(self.class_of(&put).unit_class);
        if flies && put.tile() != before.tile() {
            self.refresh_airplane_cruise(index, crate::flight_order::stored(put.bank));
        }
        assert_eq!(
            (self.units[crate::map::index(index)].x, self.units[crate::map::index(index)].y),
            point,
            "at the point"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::tests::Fixture;

    /// A fixture world adjusted by `prepare`, unscripted, seeded 3.
    fn with_fixture(prepare: impl FnOnce(&mut Fixture), body: impl FnOnce(&mut World<'_>)) {
        let mut fixture = Fixture::new();
        prepare(&mut fixture);
        let mut world = fixture.world(3);
        body(&mut world);
    }

    /// The fixture's citizen (class 2) as a land citizen (unit class 6), and its town center
    /// (class 4, three tiles) as a building (2).
    fn kinds(fixture: &mut Fixture) {
        fixture.classes[2].unit_class = 6;
        fixture.classes[4].unit_class = 2;
    }

    /// A tile of the ring is free when its list is empty, and a unit replaced this tick lies on
    /// his until the tick's deletions: with a soldier of every other tile of the ring replaced,
    /// the citizen goes to the one tile left, and with that one held too he stays.
    #[test]
    fn a_unit_replaced_this_tick_still_holds_its_tile_of_the_ring() {
        let prepare = |fixture: &mut Fixture| {
            kinds(fixture);
            fixture.classes.resize(6, crate::classes::Class::default());
            fixture.classes[5] = fixture.classes[1];
        };
        for left_open in [true, false] {
            with_fixture(prepare, |world| {
                let citizen = world.spawn(1, 2, 6.5, 6.5, None).unwrap();
                let mut ring = crate::behavior::places::Ring::new();
                world.ring((6, 6), 1, true, &mut ring);
                let open = ring.tiles()[0];
                for &tile in ring.tiles().iter().filter(|t| !left_open || **t != open) {
                    #[allow(clippy::cast_precision_loss, reason = "small tiles")]
                    let point = (tile.0 as f32 + 0.5, tile.1 as f32 + 0.5);
                    world.spawn(1, 1, point.0, point.1, None).unwrap();
                }
                world.added.ticking = true;
                world.convert_units(1, 1, 5);
                let at = world.index_of(citizen).unwrap();
                assert_eq!(world.step_beside(at, ((6, 6), 1), false), left_open);
                let tile = world.units()[crate::map::index(at)].tile();
                let tile = (i32::try_from(tile.0).unwrap(), i32::try_from(tile.1).unwrap());
                assert_eq!(tile, if left_open { open } else { (6, 6) }, "the one tile free");
            });
        }
    }

    /// `CanBeMovedOffFootprint_0062a829`'s switch, as the disassembly reads it: ambient,
    /// buildings, airplanes, 9 to 12, 19, 20, 24, 25 and the fortress stay; a resource moves
    /// only when its class does.
    #[test]
    fn the_unit_classes_moved_off_a_footprint() {
        let moved: [i32; 18] = [4, 5, 6, 7, 8, 13, 14, 15, 16, 17, 18, 21, 22, 23, 26, 27, 28, 30];
        let stay: [i32; 12] = [0, 2, 3, 9, 10, 11, 12, 19, 20, 24, 25, 29];
        assert!(moved.iter().all(|c| movable_class(*c, 0.0)));
        assert!(stay.iter().all(|c| !movable_class(*c, 1.0)));
        assert!(movable_class(1, 0.5), "a resource that moves");
        assert!(!movable_class(1, 0.0), "a resource that does not");
        assert!(movable_class(41, 0.0), "every class from 30");
    }

    /// A three-tile site at (6, 5) finished with an idle citizen on its middle tile: the
    /// footprint lists the site once (made unique: it is wider than a tile) and the citizen;
    /// the citizen tries every free ring tile nearest the corner (8, 5) first, so it ends on
    /// the farthest, (5, 8), stopped. The site is not moved. (Unscripted, it is not set Idle.)
    #[test]
    fn a_finished_site_puts_a_standing_unit_on_its_farthest_ring_tile() {
        with_fixture(kinds, |world| {
            let site = world.spawn_foundation(0, 4, (7.5, 6.5)).unwrap();
            let citizen = world.spawn(0, 2, 7.5, 6.5, None).unwrap();
            world.step();
            let index = world.index_of(site).unwrap();
            let mut listed = crate::lookup::tile_units();
            let count = world.footprint_units(((6, 5), 3), &mut listed);
            assert_eq!(count, 2, "the site once and the citizen");
            let maximum = world.kind(0, 4).hit_points;
            world.unit_mut(index).hit_points = maximum;
            assert!(world.finish_construction(index, 0));
            let unit = *world.unit(citizen).unwrap();
            assert_eq!(unit.tile(), (5, 8), "the farthest ring tile from (8, 5)");
            assert_eq!((unit.x, unit.y), (5.5, 8.5), "on its centre");
            assert_eq!(unit.waypoints_left(), 0, "stopped");
            assert_eq!(world.unit(site).unwrap().tile(), (7, 6), "the site stays");
        });
    }

    /// A three-tile site at the diamond's edge, its corner on the map and its middle tile off
    /// it, is raised as the original raises it; a unit at that middle is refused.
    #[test]
    fn a_site_whose_middle_is_off_the_diamond_is_raised() {
        with_fixture(kinds, |world| {
            let side = world.map().side();
            let on = |x, y| world.map().tile(x, y).is_some();
            let mut corners = (0..side - 3).flat_map(|y| (0..side - 3).map(move |x| (x, y)));
            let (x, y) = corners.find(|&(x, y)| on(x, y) && !on(x + 1, y + 1)).expect("an edge");
            let middle = (x as f32 + 1.5, y as f32 + 1.5);
            assert!(world.spawn(0, 2, middle.0, middle.1, None).is_err(), "no unit there");
            let site = world.spawn_foundation(0, 4, middle).expect("the site");
            assert_eq!(world.unit(site).unwrap().tile(), (x + 1, y + 1));
        });
    }

    /// A citizen walking across the site keeps walking: its front waypoint is dropped, then
    /// those whose centre lies in the footprint's rectangle (6 to 8 by 5 to 7, inclusive), and
    /// it is put on the first outside: (6, 6)'s centre is inside, (8, 7)'s is not, as the
    /// rectangle ends at the last row's low edge.
    #[test]
    fn a_walking_unit_is_put_on_its_first_waypoint_off_the_footprint() {
        with_fixture(kinds, |world| {
            let site = world.spawn_foundation(0, 4, (7.5, 6.5)).unwrap();
            let citizen = world.spawn(0, 2, 6.5, 6.5, None).unwrap();
            world.step();
            let index = world.index_of(citizen).unwrap();
            let unit = world.unit_mut(index);
            unit.waypoints[..4].copy_from_slice(&[(7, 6), (6, 6), (8, 7), (9, 8)]);
            (unit.waypoint_count, unit.waypoint_next) = (4, 0);
            let site_index = world.index_of(site).unwrap();
            assert_eq!(world.evict_from_footprint(site_index), 1, "the citizen moved");
            let unit = *world.unit(citizen).unwrap();
            assert_eq!((unit.x, unit.y), (8.5, 7.5), "(8, 7)'s centre lies past y = 7");
            assert_eq!(unit.waypoints_left(), 2, "two dropped, walking on to it");
        });
    }

    /// A carrier (unit class 21) made on a tile moves what stands there to the farthest tile of
    /// the ring round it, (7, 7) of those round (6, 6), as it is made (00606c31): NeoEE's Dock
    /// let one out onto a fish at tick 8,487 of air game 9204. Another ship moves nobody, and
    /// neither does a carrier read from a file, which nothing initializes.
    #[test]
    fn a_carrier_made_on_a_unit_moves_it_off_its_tile() {
        for (unit_class, made, moves) in [(21, true, true), (4, true, false), (21, false, false)] {
            let classes = |fixture: &mut Fixture| {
                kinds(fixture);
                fixture.classes[1].unit_class = unit_class;
            };
            with_fixture(classes, |world| {
                let citizen = world.spawn(0, 2, 6.5, 6.5, None).unwrap();
                let at = (6.7, 6.8);
                let ship = if made {
                    world.spawn_made(0, 1, at).unwrap()
                } else {
                    world.spawn(0, 1, at.0, at.1, None).unwrap()
                };
                let left = *world.unit(citizen).unwrap();
                let expected = if moves { (7.5, 7.5) } else { (6.5, 6.5) };
                assert_eq!((left.x, left.y), expected, "unit class {unit_class}, made {made}");
                let ship = world.unit(ship).unwrap();
                assert_eq!((ship.x, ship.y), at, "the ship stays");
            });
        }
    }

    /// A carrier (unit class 21) made anew, for a priest's player, for a trigger's, or of the
    /// class its upgrade gives, is made on the old one's tile, which moves the old one
    /// (`ReplaceUnitForNewOwner_0062f2e5`, 00606c31), and stands where that one was put
    /// (`EEComplexUnit::CopyFrom` 005e980b): on the ring's farthest tile, or at the next waypoint
    /// off its tile when it was under way. Another ship (unit class 4) stays.
    #[test]
    fn a_carrier_made_anew_stands_where_the_old_one_was_moved() {
        for way in 0..3u32 {
            for (unit_class, sails) in [(21, false), (21, true), (4, false), (4, true)] {
                let classes = |fixture: &mut Fixture| {
                    kinds(fixture);
                    fixture.players = 3;
                    fixture.classes[1].unit_class = unit_class;
                    fixture.classes[3] = fixture.classes[1];
                };
                with_fixture(classes, |world| {
                    let id = world.spawn(1, 1, 6.7, 6.8, None).unwrap();
                    let at = world.index_of(id).unwrap();
                    if sails {
                        let unit = world.unit_mut(at);
                        unit.waypoints[..3].copy_from_slice(&[(6, 6), (8, 6), (9, 6)]);
                        (unit.waypoint_count, unit.waypoint_next) = (3, 0);
                    }
                    world.added.ticking = true;
                    let (new, owner) = match way {
                        0 => (world.convert(at, 2).unwrap(), 2),
                        1 => {
                            world.set_owner(at, 2);
                            (world.units()[crate::map::index(at)].id, 2)
                        }
                        _ => {
                            world.convert_units(1, 1, 3);
                            (world.units()[crate::map::index(at)].id, 1)
                        }
                    };
                    world.added.ticking = false;
                    let unit = world.unit(new).unwrap();
                    let (expected, own) = match (unit_class, sails) {
                        (21, false) => ((7.5, 7.5), (7, 7)),
                        (21, true) => ((8.5, 6.5), (8, 6)),
                        _ => ((6.7, 6.8), (6, 6)),
                    };
                    let place = (unit.x, unit.y);
                    // It keeps the tile it was made on until it steps.
                    assert_eq!(unit.tile(), (6, 6), "way {way}, {unit_class}, sails {sails}");
                    assert_eq!(place, expected, "way {way}, {unit_class}, sails {sails}");
                    assert_eq!(unit.owner, owner, "its new owner's");
                    assert_ne!(new, id, "a new unit");
                    // Its bob, the next tick, commits it where it is.
                    world.hull_bob(world.index_of(new).unwrap());
                    let unit = world.unit(new).unwrap();
                    assert_eq!((unit.x, unit.y), place, "no farther");
                    assert_eq!(unit.tile(), own, "way {way}, {unit_class}, sails {sails}");
                });
            }
        }
    }

    /// A helicopter (unit class 7) over a finished site is put on the ground of its ring tile
    /// (0055b4ad takes the height from the mesh), not at the altitude it hovered at; one on
    /// its way is put at the waypoint's own height. NeoEE's balloon in game 98003 stood on the
    /// ground so, and its slower climb showed in its steps 24 ticks later.
    #[test]
    fn an_evicted_flier_is_put_on_the_ground_or_at_its_waypoints_height() {
        let fliers = |fixture: &mut Fixture| {
            kinds(fixture);
            fixture.classes[2].unit_class = 7;
            fixture.classes[2].flight.height = 3.0;
        };
        with_fixture(fliers, |world| {
            let balloon = world.spawn(0, 2, 7.5, 6.5, None).unwrap();
            let index = world.index_of(balloon).unwrap();
            world.unit_mut(index).z = 3.0;
            let building = world.spawn_made(0, 4, (7.5, 6.5)).unwrap();
            assert_eq!(world.gain_finished(building), 1, "the balloon moved");
            let unit = *world.unit(balloon).unwrap();
            assert_eq!(unit.tile(), (5, 8), "the farthest ring tile");
            assert_eq!(Some(unit.z), world.map().height_at(unit.x, unit.y), "on the ground");
            let unit = world.unit_mut(index);
            (unit.x, unit.y, unit.z) = (6.5, 6.5, 0.0);
            unit.waypoints[..2].copy_from_slice(&[(6, 6), (9, 8)]);
            unit.waypoint_heights[..2].copy_from_slice(&[2.5, 2.75]);
            (unit.waypoint_count, unit.waypoint_next) = (2, 0);
            world.moved(index);
            let site = world.index_of(building).unwrap();
            assert_eq!(world.evict_from_footprint(site), 1, "on its way");
            let unit = *world.unit(balloon).unwrap();
            assert_eq!((unit.x, unit.y, unit.z), (9.5, 8.5, 2.75), "at its waypoint");
        });
    }

    /// A walker on a slope is put on its next waypoint at the waypoint's height, 0, not the
    /// ground's, and an attacker leading it finds no direction to its path, so goes to its own
    /// place (0062c963: the cosine is not a number); game 6109's archer went 15 tiles off.
    #[test]
    fn an_evicted_walker_stands_at_its_waypoints_height() {
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        let sloped = |fixture: &mut Fixture| {
            kinds(fixture);
            fixture.shape(|x, y| 0.01 * (x + y) as f32);
        };
        with_fixture(sloped, |world| {
            let walker = world.spawn(0, 2, 7.5, 6.5, None).unwrap();
            let building = world.spawn_made(0, 4, (7.5, 6.5)).unwrap();
            let index = world.index_of(walker).unwrap();
            let unit = world.unit_mut(index);
            (unit.x, unit.y) = (6.5, 6.5);
            unit.waypoints[..3].copy_from_slice(&[(6, 6), (9, 8), (10, 8)]);
            (unit.waypoint_count, unit.waypoint_next) = (3, 0);
            world.moved(index);
            assert_eq!(world.gain_finished(building), 1, "on its way");
            let unit = *world.unit(walker).unwrap();
            assert_eq!((unit.x, unit.y, unit.z), (9.5, 8.5, 0.0), "at its waypoint, its height");
            assert!(world.map().height_at(9.5, 8.5).unwrap() > 0.0, "over the slope");
            assert_eq!(unit.waypoints_left(), 2, "still on it");
            let attacker = Unit { x: 3.5, y: 4.5, ..unit };
            assert_eq!(world.lead_point(&attacker, &unit), (9.5, 8.5, 0.0), "no lead");
        });
    }

    /// A building upgraded in place moves the units over it as it is gained, and the one it
    /// replaces, dead, is still on the lists (0063617e reads them, 0062f2e5 kills it after): wider
    /// than a tile, it has them taken by id, highest first, not by tile. The first takes the ring's
    /// farthest tile.
    #[test]
    fn units_over_an_upgraded_building_are_moved_by_id() {
        let fliers = |fixture: &mut Fixture| {
            kinds(fixture);
            fixture.classes[2].unit_class = 7;
            fixture.classes[3] = fixture.classes[4];
        };
        with_fixture(fliers, |world| {
            let building = world.spawn(0, 4, 7.5, 6.5, None).unwrap();
            let first = world.spawn(0, 2, 4.5, 4.5, None).unwrap();
            let second = world.spawn(0, 2, 3.5, 3.5, None).unwrap();
            world.step();
            for (id, place) in [(first, (7.5, 6.5)), (second, (6.5, 5.5))] {
                let index = world.index_of(id).unwrap();
                let unit = world.unit_mut(index);
                (unit.x, unit.y) = place;
                world.moved(index);
            }
            world.added.ticking = true;
            world.convert_units(0, 4, 3);
            assert!(world.unit(building).is_none(), "rebuilt under a new id");
            assert!(second > first, "made later");
            assert_eq!(world.unit(second).unwrap().tile(), (5, 8), "the farthest ring tile");
            assert_ne!(world.unit(first).unwrap().tile(), (5, 8), "another");
        });
    }

    /// A bird put on its waypoint takes its cruise altitude there and then, as the commit does on
    /// a new tile (005f043b): over flat ground the waypoint's own height (005fb3b7). NeoEE's eagle
    /// of the mixed game 1103 did at tick 4831, and the port's a tick later, 0.027 lower.
    #[test]
    fn an_evicted_bird_takes_its_cruise_altitude_at_once() {
        let birds = |fixture: &mut Fixture| {
            kinds(fixture);
            fixture.classes[2].unit_class = 28;
        };
        with_fixture(birds, |world| {
            let eagle = world.spawn(0, 2, 7.5, 6.5, None).unwrap();
            let index = world.index_of(eagle).unwrap();
            let building = world.spawn_made(0, 4, (7.5, 6.5)).unwrap();
            let unit = world.unit_mut(index);
            (unit.x, unit.y, unit.z) = (6.5, 6.5, 2.0);
            unit.attitude.altitude = 2.0;
            unit.waypoints[..2].copy_from_slice(&[(6, 6), (9, 8)]);
            unit.waypoint_heights[..2].copy_from_slice(&[2.5, 2.75]);
            (unit.waypoint_count, unit.waypoint_next) = (2, 0);
            world.moved(index);
            let site = world.index_of(building).unwrap();
            assert_eq!(world.evict_from_footprint(site), 1, "on its way");
            let unit = *world.unit(eagle).unwrap();
            assert_eq!((unit.x, unit.y, unit.z), (9.5, 8.5, 2.75), "at its waypoint");
            assert_eq!(unit.attitude.altitude, 2.75, "cruising at its height");
        });
    }

    /// A standing unit with walks queued behind its goal is put on each free ring tile in turn,
    /// stopped and set Idle (0055b4ad: `StopMoving`, `SetAction(5000)`), and each Idle entry
    /// pops the head and takes the next walk up (PrepareToMove), routed at once. So it leaves
    /// the last tile with waypoints and with one goal fewer for each tile it stood on. The port
    /// once claimed it left stopped, and an original autosave panicked there (a computer
    /// player's unit, whose idle hook gave the walk again).
    #[test]
    fn an_evicted_unit_takes_up_its_queued_walk() {
        use crate::behavior::{Facing, Goal, Point, Target};
        crate::behavior::tests::with_script_and(0, kinds, |world| {
            let citizen = world.spawn(1, 2, 7.5, 6.5, None).unwrap();
            world.step();
            let index = world.index_of(citizen).unwrap();
            let at = |(x, y)| Target::Location { x, y, point: Point::Centre, facing: Facing::NONE };
            let goal = |xy| Goal { target: at(xy), player: false, attempts: 0 };
            world.push_goal(index, goal((7, 6)), false);
            let mut walks = 0u32;
            while walks < 64 {
                world.append_goal(index, goal((11, 1)));
                walks += 1;
            }
            world.stop(index);
            let building = world.spawn_made(1, 4, (7.5, 6.5)).unwrap();
            assert_eq!(world.gain_finished(building), 1, "the citizen moved");
            let unit = *world.unit(citizen).unwrap();
            assert_eq!(unit.tile(), (5, 8), "the farthest ring tile");
            assert!(matches!(unit.goal.target, Target::Location { x: 11, y: 1, .. }), "a walk");
            assert!(unit.queued.len() < walks, "a goal popped for each tile");
            assert_eq!(unit.action, crate::behavior::action::PREPARE_TO_MOVE, "taken up");
            assert!(unit.waypoints_left() > 0, "routed on");
        });
    }

    /// A building made finished in play (`SetConstructionFinished(1, ..)` after `CreateUnit`,
    /// as a trigger or the editor makes one) moves the citizen standing on its footprint to
    /// the same ring tile a finished site does; the citizen made finished is no building, so
    /// gaining it moves nobody, and a site still to build moves nobody either.
    #[test]
    fn a_building_made_finished_moves_the_units_off_its_footprint() {
        with_fixture(kinds, |world| {
            let citizen = world.spawn(0, 2, 7.5, 6.5, None).unwrap();
            world.step();
            assert_eq!(world.gain_finished(citizen), 0, "a citizen is no building");
            let site = world.spawn_foundation(0, 4, (7.5, 6.5)).unwrap();
            assert_eq!(world.gain_finished(site), 0, "a site waits for its builders");
            let building = world.spawn_made(0, 4, (7.5, 6.5)).unwrap();
            assert_eq!(world.gain_finished(building), 1, "the citizen moved");
            assert_eq!(world.unit(citizen).unwrap().tile(), (5, 8), "the farthest ring tile");
            assert_eq!(world.unit(building).unwrap().tile(), (7, 6), "the building stays");
        });
    }

    /// A volcano rising at tile (7, 6) with a three-tile object clears the square from (6, 5)
    /// (`MoveUnitsOffFootprint_004ad368`): a citizen on it ends on the same farthest ring tile a
    /// finished site gives; one with no hit points left stays, as `CanBeMovedOffFootprint_0062a829`
    /// refuses it (`+0x3c`, `jle` at 0062a834), and so does a citizen off the square.
    #[test]
    fn a_rising_volcano_moves_the_living_off_its_square() {
        with_fixture(kinds, |world| {
            let citizen = world.spawn(0, 2, 7.5, 6.5, None).unwrap();
            let dying = world.spawn(1, 2, 6.5, 5.5, None).unwrap();
            let away = world.spawn(1, 2, 4.5, 6.5, None).unwrap();
            world.step();
            let index = world.index_of(dying).unwrap();
            world.unit_mut(index).hit_points = 0;
            assert_eq!(world.clear_volcano_footprint((7, 6), 3), 1, "the living one");
            assert_eq!(world.unit(citizen).unwrap().tile(), (5, 8), "the farthest ring tile");
            assert_eq!(world.unit(dying).unwrap().tile(), (6, 5), "no hit points, not moved");
            assert_eq!(world.unit(away).unwrap().tile(), (4, 6), "off the square, it stays");
        });
    }

    /// A volcano rising under a standing helicopter puts it beside its square at the cruise
    /// altitude toward the tile (004ad6ea), not on the ground as a building's gain does, so its
    /// first steps on are level.
    #[test]
    fn a_rising_volcano_leaves_a_flier_aloft() {
        let fliers = |fixture: &mut Fixture| {
            kinds(fixture);
            fixture.classes[2].unit_class = 7;
            fixture.classes[2].flight.height = 3.0;
        };
        with_fixture(fliers, |world| {
            let flier = world.spawn(0, 2, 7.5, 6.5, None).unwrap();
            let index = world.index_of(flier).unwrap();
            world.unit_mut(index).z = 2.875;
            assert_eq!(world.clear_volcano_footprint((7, 6), 3), 1, "moved");
            let unit = *world.unit(flier).unwrap();
            assert_eq!(unit.tile(), (5, 8), "the farthest ring tile");
            let ground = world.map().height_at(unit.x, unit.y).unwrap();
            assert_eq!(unit.z, ground + 3.0, "its flight height over flat ground");
        });
    }

    /// The building is wider than a tile, so its footprint's units are sorted by unit id, highest
    /// first (0063964f, `ja` at 0063c871), as they are then moved. Seen against NeoEE on
    /// 2026-12-22: a site finished over two idle citizens with one free tile beside it, and the
    /// newer took it.
    #[test]
    fn a_footprints_units_are_moved_by_id() {
        with_fixture(kinds, |world| {
            let older = world.spawn(0, 2, 6.5, 5.5, None).unwrap();
            let newer = world.spawn(0, 2, 7.5, 6.5, None).unwrap();
            let site = world.spawn_foundation(0, 4, (7.5, 6.5)).unwrap();
            let mut listed = crate::lookup::tile_units();
            let count = world.footprint_units(((6, 5), 3), &mut listed);
            let mut ids = [site, newer, older];
            ids.sort_unstable_by(|a, b| b.cmp(a));
            assert_eq!(&listed[..count], &ids.map(|id| world.index_of(id).unwrap()));
        });
    }
}

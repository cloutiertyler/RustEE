//! A ship's water mode (`EEComplexUnit+0x2e0`, `SetWaterMode_005ea17a`; `notes/world.md` 3.3):
//! which of the shore's water tiles it may enter as it moves.
//!
//! Every water tile carries the map analysis's signed byte (`+0x14`, `FUN_00426577`): negative
//! on a shore tile, positive beside one, zero in open water. A unit of a class on water
//! (`class+0x5d4` bit 2, `crate::collision`'s water classes) holds a mode: 0 lets it in
//! anywhere, 2 keeps it off shore tiles, 3 off shore tiles and the tiles beside them. The class's
//! movement kind (`class+0x4e8`, `dbobjects` 0x7c) picks the mode the unit starts with and takes
//! again on entering Idle (kind 1 mode 2, kind 2 mode 3, else 0); PrepareToMove picks it from
//! the water tile the unit stands on, so a ship that stands on a shore tile may leave by the
//! shore (mode 0), and one of kind 2 beside a shore may leave by the tiles beside it (mode 2).
//!
//! The mode is read by every test of a tile a ship might enter (`IsTilePassableForUnit_0062c7c8`,
//! the naval static collision `EEPMNaval::ResolveStaticCollision` 00550300 and
//! `EEPMSubmergedNaval`'s, and the sea path modifiers' `IsTilePassable`, 004135b5 and 00413ca0):
//! a negative byte refuses mode 2 and 3, a positive one mode 3. Units of other classes keep
//! mode 0, so the tests let them by.

use crate::units::Unit;
use crate::world::World;

/// The modes (`+0x2e0`): anywhere, off shore tiles, off shore tiles and those beside them.
pub const ANYWHERE: u8 = 0;
pub const OFF_SHORE: u8 = 2;
pub const OFF_COAST: u8 = 3;

/// The mode a new unit of `class` starts in (`EEComplexUnit::Initialize_005ed24b` calls
/// `SetWaterMode_005ea17a(0)`): its class's own.
pub fn class_mode(class: &crate::classes::Class) -> u8 {
    let water = crate::collision::on_water(class.unit_class);
    let own = mode(ANYWHERE, water, class.movement_kind, None);
    assert!(water || own == ANYWHERE, "land units keep mode 0");
    own
}

/// The mode a unit of a class on water (`water`) of movement `kind` takes
/// (`SetWaterMode_005ea17a`). `under` is `None` for the class's own mode (the call with 0, at
/// creation and on entering Idle), or the tile's class and signed byte for the call with 1
/// (PrepareToMove). `current` is kept where the original returns without a write: a class not on
/// water asked from its tile, or a tile that is not deep (1) or shallow (10) water.
pub fn mode(current: u8, water: bool, kind: i32, under: Option<(u8, i8)>) -> u8 {
    assert!(current <= OFF_COAST && current != 1, "a mode the original sets");
    let next = match under {
        None if !water => ANYWHERE,
        None => match kind {
            1 => OFF_SHORE,
            2 => OFF_COAST,
            _ => ANYWHERE,
        },
        Some(_) if !water => current,
        Some((class, _)) if !is_water_tile(class) => current,
        Some((_, value)) if value < 0 || kind == 0 => ANYWHERE,
        Some((_, value)) if (value > 0 && kind == 2) || kind == 1 => OFF_SHORE,
        Some(_) if kind == 2 => OFF_COAST,
        Some(_) => ANYWHERE,
    };
    assert!(matches!(next, ANYWHERE | OFF_SHORE | OFF_COAST), "one of the three modes");
    assert!(water || next == ANYWHERE || next == current, "only water classes leave mode 0");
    next
}

/// Whether a unit in `mode` may enter a tile whose signed byte is `value` (the depth test of
/// `EEAIPathGoalModifierSea::IsTilePassable` 004135b5 and its siblings): open water always; a
/// shore tile (negative) only in mode 0; a tile beside a shore (positive) in any mode but 3.
pub fn allows(mode: u8, value: i8) -> bool {
    assert!(mode <= OFF_COAST && mode != 1, "a mode the original sets");
    let allowed = match value {
        0 => true,
        ..0 => mode == ANYWHERE,
        _ => mode != OFF_COAST,
    };
    assert!(allowed || value != 0, "open water lets every ship in");
    assert!(allowed || mode != ANYWHERE, "mode 0 lets a ship in anywhere");
    allowed
}

/// Deep (1) or shallow (10) water, the tiles the original asks the byte of.
fn is_water_tile(class: u8) -> bool {
    let water =
        class == crate::map::TILE_CLASS_DEEP_WATER || class == crate::map::TILE_CLASS_SHALLOW_WATER;
    assert!(!water || class != 0, "land is not water");
    water
}

impl World<'_> {
    /// Sets the unit's water mode (`SetWaterMode_005ea17a`): from its class alone, or, with
    /// `from_tile`, from the water tile it stands on.
    pub(crate) fn set_water_mode(&mut self, index: u32, from_tile: bool) {
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        let unit = self.units()[crate::map::index(index)];
        let class = self.class_of(&unit);
        let (water, kind) = (crate::collision::on_water(class.unit_class), class.movement_kind);
        let under = from_tile.then(|| self.tile_byte(&unit)).flatten();
        // A unit off the map has no tile (`+0x14` null), and the call with 1 then writes nothing.
        if from_tile && under.is_none() {
            return;
        }
        let next = mode(unit.water_mode, water, kind, under);
        self.unit_mut(index).water_mode = next;
        assert!(water || next == ANYWHERE || next == unit.water_mode, "land keeps mode 0");
    }

    /// Whether `unit`'s water mode lets it onto tile `(x, y)` (on the grid).
    pub(crate) fn water_allows(&self, unit: &Unit, (x, y): (u32, u32)) -> bool {
        assert!(x < self.map().side() && y < self.map().side(), "a tile on the grid");
        unit.water_mode == ANYWHERE || allows(unit.water_mode, self.map().value(x, y))
    }

    /// The class and signed byte of the tile the unit stands on, `None` off the map.
    fn tile_byte(&self, unit: &Unit) -> Option<(u8, i8)> {
        if unit.held {
            return None;
        }
        let (x, y) = unit.tile();
        let tile = self.map().tile(x, y)?;
        assert!(x < self.map().side() && y < self.map().side(), "a tile on the map");
        Some((tile.class, self.map().value(x, y)))
    }
}

#[cfg(test)]
mod tests {
    use super::{ANYWHERE, OFF_COAST, OFF_SHORE, allows, mode};
    use crate::map::{TILE_CLASS_DEEP_WATER, TILE_CLASS_SHALLOW_WATER};

    /// The class's own mode (the call with 0): kind 1 keeps off the shore, kind 2 off the coast,
    /// kind 0 anywhere, and a class not on water always mode 0, whatever it held.
    #[test]
    fn a_class_starts_in_its_kinds_mode() {
        assert_eq!(mode(ANYWHERE, true, 1, None), OFF_SHORE);
        assert_eq!(mode(ANYWHERE, true, 2, None), OFF_COAST);
        assert_eq!(mode(OFF_COAST, true, 0, None), ANYWHERE);
        assert_eq!(mode(OFF_SHORE, false, 2, None), ANYWHERE);
    }

    /// From its tile (the call with 1): a shore tile frees every kind; beside a shore a kind 2
    /// ship takes mode 2; in open water kind 2 keeps mode 3 and kind 1 mode 2; land and classes
    /// not on water keep what they had.
    #[test]
    fn prepare_to_move_takes_the_mode_from_the_tile() {
        let deep = TILE_CLASS_DEEP_WATER;
        assert_eq!(mode(OFF_COAST, true, 2, Some((deep, -12))), ANYWHERE);
        assert_eq!(mode(OFF_SHORE, true, 1, Some((TILE_CLASS_SHALLOW_WATER, -10))), ANYWHERE);
        assert_eq!(mode(OFF_COAST, true, 2, Some((deep, 20))), OFF_SHORE);
        assert_eq!(mode(ANYWHERE, true, 2, Some((deep, 0))), OFF_COAST);
        assert_eq!(mode(ANYWHERE, true, 1, Some((deep, 0))), OFF_SHORE);
        assert_eq!(mode(ANYWHERE, true, 1, Some((deep, 30))), OFF_SHORE);
        assert_eq!(mode(OFF_COAST, true, 0, Some((deep, 30))), ANYWHERE);
        assert_eq!(mode(OFF_COAST, true, 2, Some((0, -10))), OFF_COAST, "land: no write");
        assert_eq!(mode(ANYWHERE, false, 2, Some((deep, 0))), ANYWHERE, "not on water");
    }

    /// The depth test: open water lets every mode in, a shore tile only mode 0, a tile beside a
    /// shore every mode but 3.
    #[test]
    fn the_depth_test_follows_the_mode() {
        for value in [i8::MIN, -10, 0, 10, i8::MAX] {
            assert!(allows(ANYWHERE, value));
        }
        assert!(allows(OFF_COAST, 0) && allows(OFF_SHORE, 0));
        assert!(!allows(OFF_SHORE, -10) && allows(OFF_SHORE, 10));
        assert!(!allows(OFF_COAST, -10) && !allows(OFF_COAST, 10));
    }
}

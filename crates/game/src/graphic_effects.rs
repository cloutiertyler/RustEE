//! What the simulation reads of the graphic effects (`dbgfxeffects`): which records the game
//! loads and their type. `LoadGraphicEffects_004d1340` makes an `EEGraphicEffect` only for a
//! record whose id (`0x68`) is at least 1, leaving a null in that position, and
//! `GetGraphicEffect_00404c83` hands back null past the table's end. A scenario's graphic effect
//! (game kind 3, `crate::triggers`) does nothing without one, and draws from the synchronized
//! generator to place one that is neither rain nor snow (`FUN_004fbd2a` makes those over a
//! whole area), so the record's presence and type decide the draws.

use crate::effects::CatalogError;

/// A position the game holds no graphic effect for.
pub const NONE: i32 = i32::MIN;
/// The types `FUN_004fbd2a` makes over an area: rain (`EEE3DRain`) and snow (`EEE3DSnow`).
pub const RAIN: i32 = 0x2a;
pub const SNOW: i32 = 0x3d;
/// Records the table holds at most (the user's has a few hundred).
pub const GRAPHIC_EFFECTS_MAX: usize = 4096;

/// Reads each `dbgfxeffects` record's type into `types`, by position, [`NONE`] for one the game
/// does not load (id below 1); returns how many records the file holds.
pub fn load_types(file: &[u8], types: &mut [i32]) -> Result<u32, CatalogError> {
    use db::generated::dbgfxeffects;
    let table = db::Table::parse(file, dbgfxeffects::RECORD_BYTES).map_err(CatalogError::Table)?;
    if crate::map::index(table.count()) > types.len().min(GRAPHIC_EFFECTS_MAX) {
        return Err(CatalogError::TooMany);
    }
    types.fill(NONE);
    for position in 0..table.count() {
        let row = dbgfxeffects::Row::new(table.record(position).expect("in range")).expect("whole");
        if row.id() >= 1 {
            types[crate::map::index(position)] = row.effect_type();
        }
    }
    assert!(crate::map::index(table.count()) <= types.len(), "a type per record");
    assert!(types[crate::map::index(table.count())..].iter().all(|t| *t == NONE), "the rest");
    Ok(table.count())
}

/// The type of the graphic effect at `position` (`GetGraphicEffect_00404c83`, its `+0x54`),
/// `None` where the game holds none.
pub fn type_at(types: &[i32], position: u32) -> Option<i32> {
    let found = types.get(crate::map::index(position)).copied().filter(|t| *t != NONE);
    assert!(types.len() <= GRAPHIC_EFFECTS_MAX, "a bounded table");
    found
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec;

    /// Two records, the first with id 0 (not loaded) and the second rain: the first reads as
    /// none, the second as rain, and a position past the table as none.
    #[test]
    fn only_records_with_an_id_hold_an_effect() {
        let bytes = db::generated::dbgfxeffects::RECORD_BYTES as usize;
        let mut file = 2u32.to_le_bytes().to_vec();
        for (id, kind) in [(0i32, 5i32), (1, RAIN)] {
            let mut record = vec![0u8; bytes];
            record[0x68..0x6c].copy_from_slice(&id.to_le_bytes());
            record[0x6c..0x70].copy_from_slice(&kind.to_le_bytes());
            file.extend_from_slice(&record);
        }
        let mut types = [0; 4];
        assert_eq!(load_types(&file, &mut types), Ok(2));
        assert_eq!(type_at(&types, 0), None, "id 0 is not loaded");
        assert_eq!(type_at(&types, 1), Some(RAIN));
        assert_eq!(type_at(&types, 3), None, "past the table");
    }
}

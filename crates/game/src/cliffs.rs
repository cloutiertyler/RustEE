//! The map's cliffs as a scenario's map is restored (`notes/world.md` 1.8): the cliff sets of
//! `dbcliffterrain` (`EECliffTerrainTable::Load` 004d5c0a), the set and default terrain a map
//! chunk names (`EEMap::Restore` 0051241d), and the painter in `rts_engine::cliffs`.

use rts_engine::cliffs::CliffSet;
use rts_engine::map::Map;

/// The most cliff sets the table holds; the game's has three (default, winter, rocky).
pub const CLIFF_SETS_MAX: usize = CLIFF_SETS_MAX_U32 as usize;
const CLIFF_SETS_MAX_U32: u32 = 16;

/// The cliff sets by position. A record whose id is negative is skipped, leaving its position
/// empty, and the first present one is the default (`DAT_008d1fe8`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CliffSets {
    sets: [Option<CliffSet>; CLIFF_SETS_MAX],
    count: u32,
}

impl CliffSets {
    /// Reads `dbcliffterrain`. A set whose terrains are not both terrain positions is left
    /// empty, as a record the game could not use.
    pub fn parse(file: &[u8]) -> Result<CliffSets, db::Error> {
        use db::generated::dbcliffterrain::{RECORD_BYTES, Row};
        let table = db::Table::parse(file, RECORD_BYTES)?;
        let mut sets = CliffSets::default();
        for position in 0..table.count().min(CLIFF_SETS_MAX_U32) {
            let row = Row::new(table.record(position).expect("in range")).expect("whole records");
            let terrains = (u8::try_from(row.terrain_first()), u8::try_from(row.terrain_last()));
            if let (true, (Ok(first), Ok(last))) = (row.id() >= 0, terrains) {
                sets.sets[rts_engine::map::index(position)] = Some(CliffSet { first, last });
            }
            sets.count = position + 1;
        }
        assert!(sets.count as usize <= CLIFF_SETS_MAX, "a bounded table");
        assert!(sets.sets[sets.count as usize..].iter().all(Option::is_none), "none past the end");
        Ok(sets)
    }

    /// The set a map chunk names, or the default when it names none the table holds
    /// (`EEMap::Restore`'s check against `FUN_00513b94`). `None` only for an empty table.
    pub fn chosen(&self, named: u32) -> Option<CliffSet> {
        let named = usize::try_from(named).ok().filter(|n| *n < self.count as usize);
        let set = named.and_then(|n| self.sets[n]).or_else(|| self.sets.iter().find_map(|s| *s));
        assert!(set.is_some() || self.sets.iter().all(Option::is_none), "a default when any");
        assert!(self.count as usize <= CLIFF_SETS_MAX, "a bounded table");
        set
    }
}

/// What `EEMap::Restore` does to a scenario's map after its tiles are read: every tile painted
/// with a cliff terrain is repainted with the map's default terrain, then the cliff painter
/// runs over the whole map with the map's cliff set. `classes` is the class of each terrain
/// position, as `Map::load` took it. The default terrain is one of them: a chunk that names one
/// the table lacks has had it replaced as it was read (`scenario::map::mend_terrains`).
pub fn restore(
    map: &mut Map<'_>,
    source: &scenario::map::Map<'_>,
    classes: &[u8],
    sets: &CliffSets,
) {
    assert!(!classes.is_empty(), "a map has terrains");
    let default = u8::try_from(source.default_terrain)
        .ok()
        .filter(|t| usize::from(*t) < classes.len())
        .expect("a default terrain the table holds");
    let Some(set) = sets.chosen(source.cliff_set) else { return };
    rts_engine::cliffs::restore(map, classes, default, set);
    assert!(map.side() == source.side_a + source.side_b, "the same map");
}

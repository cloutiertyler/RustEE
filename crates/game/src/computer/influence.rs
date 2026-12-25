//! The influence grid (`EEInfluenceTable`, `DAT_00918e20`, built by `FUN_004a028d` over an
//! `std::RTSRegionTable<>` of nine-tile cells, `FUN_004a07c9(map, 9)`), read in the
//! decompilation and the disassembly of the user's `Empire Earth.exe`.
//!
//! **What it holds** **[sure]**. One record per cell (`side / 9` rounded up on each axis), each
//! an array of per-player values indexed by the player's index (`+0x45c`) and one more entry
//! for all players together (the table's `+0x18`, the player count). `EEUnit::SetTile`
//! (00616f9d, the calls at 00617120 and 006171f7) takes a unit's class threat value
//! (`class+0x540`, `ai_threat_value`) out of its old tile's cell (`FUN_004a056b`, each entry
//! held at 0) and puts it into the new one's (`FUN_004a04fd`), for both its owner's entry and
//! the all-players entry, when the value is not zero; the player's slot 14 (`EEPlayer::
//! ReleaseUnitAndInfluence_00559db2`) takes it out as the player lets the unit go, and the
//! restore (`RelistUnitsAfterRestore_005313d6`) puts every unit back. So a cell's entry for a
//! player is the sum of the threat values of that player's units standing in it.
//!
//! **The port** keeps no grid: the few readers ported ask it of the units directly, each counted
//! in the cell of its anchor tile (`+0x1c`, `+0x20`, the footprint's low corner, as `SetTile`
//! files it). A dead unit counts until its player lets it go: 00559db2 runs from
//! `DeleteQueuedUnits` (0055f947), at the end of the tick in which its Dead action is over, when
//! the port takes its anchor off the map (`World::take_off_tiles`) **[sure]**. The readers:
//! the sea's kind 10 re-test (`EECPASGSea::IsKind1TaskActive` 0044f23e, through
//! `FUN_004a0651`), the kind 2 dispatch (`CanDispatchKind2`, slot 105, through
//! `InfluenceValueAtPoint_004446ef`) and the threat test (`IsResourceSiteThreatened` 004660b9,
//! `computer::keep_outs`).

use crate::world::World;

/// The cell side in tiles (`FUN_004a07c9(map, 9)`).
pub const CELL_TILES: u32 = 9;

/// The cell of `tile`: each coordinate divided by the side (`idiv` on a tile, never negative).
pub fn cell_of((x, y): (u32, u32)) -> (u32, u32) {
    let cell = (x / CELL_TILES, y / CELL_TILES);
    assert!(cell.0 * CELL_TILES <= x, "never past the tile");
    assert!(cell.1 * CELL_TILES <= y, "never past the tile");
    cell
}

/// The influence cell of unit `index`'s anchor tile (`+0x1c`, `+0x20`: its footprint's low
/// corner, under which `EEUnit::SetTile` files its threat), `None` off the map or held, or
/// made in this tick and not yet placed (but for one rebuilt in it, whose old self is still filed
/// there, `crate::rebuilt`): `EEComplexUnit::Initialize_005ed24b` sets its tile
/// without notifying, and the tick's end files it (`RelistUnitsAfterRestore_005313d6`'s
/// `FUN_004a04fd`, `crate::unit_list`), as it lists it on its tiles (the port's stamp).
pub(super) fn anchor_cell(world: &World<'_>, index: u32) -> Option<(i32, i32)> {
    let tile = world.hot[crate::map::index(index)].tile;
    let unit = &world.units()[crate::map::index(index)];
    if tile == crate::contacts::END || unit.listed == 0 && !unit.rebuilt {
        return None;
    }
    let (x, y) = (tile % 512, tile / 512);
    let cell = cell_of((x, y));
    assert!(x < 512 && y < 512, "a tile of the largest map");
    assert!(cell.0 < 512 / CELL_TILES + 1 && cell.1 < 512 / CELL_TILES + 1, "a cell");
    Some((i32::try_from(cell.0).expect("small"), i32::try_from(cell.1).expect("small")))
}

/// Region cells along an influence cell.
const ALONG: i32 = CELL_TILES as i32 / crate::regions::REGION_TILES;
const _: () = assert!(ALONG * crate::regions::REGION_TILES == CELL_TILES as i32, "whole cells");

/// Calls `visit` with every unit filed in the influence cells from `low` to `high`
/// inclusive, those off the grid passed over, until it answers false. A unit is filed under its
/// anchor tile ([`anchor_cell`]), as the region table files it, and a cell is three region cells
/// a side, so the walk reads those cells' chains (`crate::region_cells`) and no unit elsewhere.
/// One replaced this tick is filed still (`World::replaced_still_filed`), and its new unit is not.
/// The order is no order of the original's: the visitors sum, or ask whether one is there.
fn each_filed(
    world: &World<'_>,
    (low, high): ((i32, i32), (i32, i32)),
    visit: &mut dyn FnMut(&crate::units::Unit) -> bool,
) {
    let side = crate::region_cells::SIDE_CELLS;
    let span = |from: i32, to: i32| (from.max(0) * ALONG)..((to + 1) * ALONG).clamp(0, side);
    for y in span(low.1, high.1) {
        for x in span(low.0, high.0) {
            let cell = crate::region_cells::Cells::at(x, y).expect("clamped to the table");
            let mut at = world.region_cells.first(cell);
            for _ in 0..world.unit_count {
                if at == crate::region_cells::NONE {
                    break;
                }
                // A wide building is filed in its anchor's cell, its own node's, alone, and a
                // body still falling until it is deleted.
                let slot = world.region_cells.slot(at);
                let filed = slot == at && anchor_cell(world, slot).is_some();
                if filed && !visit(&world.units()[crate::map::index(slot)]) {
                    return;
                }
                at = world.region_cells.next(at);
            }
        }
    }
    let side = CELL_TILES as i32;
    for (unit, (x, y), _) in world.replaced_still_filed() {
        let held = (low.0..=high.0).contains(&(x / side)) && (low.1..=high.1).contains(&(y / side));
        if held && !visit(&unit) {
            return;
        }
    }
    assert!(low.0 <= high.0 && low.1 <= high.1, "a box");
}

/// `FUN_004a0651(player, box, from_world)`: the influence of the players `player` is hostile
/// to, from slot 0 when `from_world` (its third argument 1) and from slot 1 otherwise, each
/// asked by `player`'s stance word toward it (`+0x9e4`, not zero; `World::at_war`), summed over
/// the cells from `low` to `high` inclusive; a cell off the grid counts nothing
/// (`FUN_0048082c`), so a box reaching below the first cell (the threat test's, 004660b9,
/// truncates `x − 9` over 9 toward zero) counts what it holds on the grid. A unit counts in the
/// cell of its anchor tile until it is deleted, so a body still falling counts (00559db2).
pub fn hostile_in_cells(
    world: &World<'_>,
    (player, from_world): (u8, bool),
    low: (i32, i32),
    high: (i32, i32),
) -> u32 {
    assert!(low.0 <= high.0 && low.1 <= high.1, "a box");
    let first = u8::from(!from_world);
    let mut sum = 0u32;
    each_filed(world, (low, high), &mut |unit| {
        let counts = unit.owner >= first && unit.owner != player;
        if counts && world.at_war(player, unit.owner) {
            sum = sum.saturating_add(world.class_of(unit).threat_value);
        }
        true
    });
    assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
    assert!(sum == 0 || world.unit_count > 0, "someone counted");
    sum
}

/// Whether [`hostile_in_cells`] is above 0: the walk stops at the first unit that counts.
pub fn any_hostile_in_cells(
    world: &World<'_>,
    (player, from_world): (u8, bool),
    low: (i32, i32),
    high: (i32, i32),
) -> bool {
    assert!(low.0 <= high.0 && low.1 <= high.1, "a box");
    let first = u8::from(!from_world);
    let mut any = false;
    each_filed(world, (low, high), &mut |unit| {
        any = unit.owner >= first
            && unit.owner != player
            && world.at_war(player, unit.owner)
            && world.class_of(unit).threat_value != 0;
        !any
    });
    assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
    any
}

/// Whether `EEInfluenceTable::SumOthersValueInWorldRect_0063dad6` is above 0 for the box of
/// tiles from `low` to `high`: its corners divided by the cell's side (truncating), any cell of
/// them, on the grid, holding threat of a player other than `player` (the all-players entry less
/// its own, `EEInfluenceTable::GetOthersValue` 004a0869), whatever the stances. A cell is three
/// region cells a side, so the walk goes over the region table's cells (`crate::regions`) and
/// stops at the first such unit.
pub fn others_in_tiles(
    world: &World<'_>,
    player: u8,
    (low, high): ((i32, i32), (i32, i32)),
) -> bool {
    assert!(low.0 <= high.0 && low.1 <= high.1, "a box");
    assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
    let side = crate::region_cells::SIDE_CELLS;
    let span = |from: i32, to: i32| {
        let (from, to) = (from / CELL_TILES as i32, to / CELL_TILES as i32);
        (from.max(0) * ALONG)..((to + 1) * ALONG).min(side)
    };
    for x in span(low.0, high.0) {
        for y in span(low.1, high.1) {
            let cell = crate::region_cells::Cells::at(x, y).expect("clamped to the table");
            let mut at = world.region_cells.first(cell);
            for _ in 0..world.unit_count {
                if at == crate::region_cells::NONE {
                    break;
                }
                let slot = world.region_cells.slot(at);
                let unit = &world.units()[crate::map::index(slot)];
                // A wide building counts in its anchor's cell, its own node's, alone.
                let counts = slot == at && unit.owner != player && unit.listed != 0;
                if counts && world.class_of(unit).threat_value != 0 {
                    return true;
                }
                at = world.region_cells.next(at);
            }
        }
    }
    let cell = CELL_TILES as i32;
    let within = |at: i32, low: i32, high: i32| (low / cell..=high / cell).contains(&(at / cell));
    world.replaced_still_filed().any(|(unit, (x, y), _)| {
        within(x, low.0, high.0)
            && within(y, low.1, high.1)
            && unit.owner != player
            && world.class_of(&unit).threat_value != 0
    })
}

/// `FUN_004a0651(player, box, from_world)`: the influence of the players `player` is hostile
/// to, from slot 1 or with `from_world` the world's slot too ([`hostile_in_cells`]), over the
/// cells from `low` to `high` inclusive.
pub fn hostile_in_box(
    world: &World<'_>,
    (player, from_world): (u8, bool),
    low: (u32, u32),
    high: (u32, u32),
) -> u32 {
    let cell = |at: (u32, u32)| {
        (i32::try_from(at.0).expect("a cell"), i32::try_from(at.1).expect("a cell"))
    };
    let sum = hostile_in_cells(world, (player, from_world), cell(low), cell(high));
    assert!(low.0 <= high.0 && low.1 <= high.1, "a box");
    assert!(sum == 0 || from_world || world.player_count() > 1, "an enemy to count");
    sum
}

/// `FUN_0048082c(player, cell)` as `InfluenceValueAtPoint_004446ef` asks it: `player`'s own
/// entry at `cell`, the threat values of its units not yet deleted whose anchor tile lies in
/// the cell (0 off the grid).
pub fn player_at(world: &World<'_>, player: u8, cell: (u32, u32)) -> u32 {
    let mut sum = 0u32;
    let at = (i32::try_from(cell.0).expect("a cell"), i32::try_from(cell.1).expect("a cell"));
    each_filed(world, (at, at), &mut |unit| {
        if unit.owner == player {
            sum = sum.saturating_add(world.class_of(unit).threat_value);
        }
        true
    });
    assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
    assert!(sum == 0 || world.unit_count > 0, "its own units");
    sum
}

/// The box the sea's kind 10 re-test asks about: two cells round the cell of `tile` on every
/// side, the low corner held at 0 (0044f23e: the cell, then two less and two more).
pub fn box_round(tile: (u32, u32)) -> ((u32, u32), (u32, u32)) {
    let (x, y) = cell_of(tile);
    let low = (x.saturating_sub(2), y.saturating_sub(2));
    let high = (x + 2, y + 2);
    assert!(high.0 - low.0 <= 4 && high.1 - low.1 <= 4, "five cells at most");
    assert!(low.0 <= x && low.1 <= y, "round the cell");
    (low, high)
}

#[cfg(test)]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "small seeded test values"
)]
mod tests {
    extern crate std;
    use crate::world::tests::Fixture;

    /// The grid's sums as `FUN_004a0651` reads them on a 48-tile map: player 2's soldier at war
    /// with player 1 counts its threat value in the box round its cell; outside the box, or
    /// once player 1 is at peace with it, it counts nothing; player 1's own units never count.
    #[test]
    fn hostile_influence_counts_enemies_in_the_box() {
        let mut fixture = Fixture::sized(48);
        fixture.players = 3;
        fixture.classes[1].threat_value = 4;
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        world.spawn(2, 1, 45.5, 48.5, None).unwrap();
        world.spawn(1, 1, 46.5, 48.5, None).unwrap();
        let (low, high) = super::box_round((50, 48));
        assert_eq!((low, high), ((3, 3), (7, 7)), "two cells round cell (5, 5)");
        assert_eq!(super::hostile_in_box(&world, (1, false), low, high), 4, "the enemy's threat");
        let (low, high) = super::box_round((80, 48));
        assert_eq!(super::hostile_in_box(&world, (1, false), low, high), 0, "out of the box");
        world.set_war(1, 2, false);
        let (low, high) = super::box_round((50, 48));
        assert_eq!(super::hostile_in_box(&world, (1, false), low, high), 0, "at peace");
    }

    /// A killed soldier's threat stays in its cell while its body falls and goes as its player
    /// deletes it (00559db2 from `DeleteQueuedUnits` 0055f947), for all three readers.
    #[test]
    fn a_falling_body_counts_until_it_is_deleted() {
        let mut fixture = Fixture::sized(48);
        fixture.players = 3;
        fixture.classes[1].threat_value = 4;
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        let id = world.spawn(2, 1, 45.5, 48.5, None).unwrap();
        world.step();
        let (low, high) = super::box_round((50, 48));
        let cell = super::cell_of((45, 48));
        let tiles = ((36, 36), (60, 60));
        let read = |world: &crate::world::World<'_>| {
            let hostile = super::hostile_in_box(world, (1, false), low, high);
            let others = super::others_in_tiles(world, 1, tiles);
            (hostile, super::player_at(world, 2, cell), others)
        };
        assert_eq!(read(&world), (4, 4, true), "standing");
        world.units[0].hit_points = 0;
        world.kill(0);
        assert!(world.units()[0].id == id && world.units()[0].corpse > 0, "a body");
        let mut fell = 0;
        while !world.units()[0].deleted {
            assert_eq!(read(&world), (4, 4, true), "falling, after {fell} ticks");
            world.step();
            fell += 1;
            assert!(fell < 10_000, "a body goes");
        }
        assert!(fell > 1, "the body lay for a while");
        assert_eq!(read(&world), (0, 0, false), "deleted");
    }

    /// Seeded soldiers of three players with seeded wars and threat values: the sum over any
    /// box is the sum of the threats of the units of players the asker is at war with whose
    /// cell lies in it, a player's own cell is the sum over its own units there, the box round
    /// a tile holds the tile's cell and spans at most five cells with its low corner held at 0,
    /// and a cell is the tile over nine.
    #[test]
    fn seeded_sums_match_the_units_standing_in_the_cells() {
        for seed in 0..10u64 {
            let mut rng = crate::seeded::Seeded::new(seed + 1500);
            let mut fixture = Fixture::sized(48);
            fixture.players = 4;
            fixture.classes[1].threat_value = 3;
            fixture.classes.push(fixture.classes[1]);
            fixture.classes[5].threat_value = 7;
            let mut world = fixture.world(3);
            for (a, b) in [(1u8, 2u8), (1, 3), (2, 3)] {
                if rng.below(2) == 0 {
                    world.set_war(a, b, true);
                }
            }
            let mut stood = std::vec::Vec::new();
            for _ in 0..40 {
                let owner = 1 + rng.below(3) as u8;
                let class = if rng.below(2) == 0 { 1 } else { 5 };
                let at = (14.5 + rng.below(70) as f32, 14.5 + rng.below(70) as f32);
                if let Ok(id) = world.spawn(owner, class, at.0, at.1, None) {
                    let unit = world.unit(id).unwrap();
                    stood.push((
                        owner,
                        super::cell_of(unit.tile()),
                        if class == 1 { 3 } else { 7 },
                    ));
                }
            }
            for _ in 0..12 {
                let player = 1 + rng.below(3) as u8;
                let tile = (rng.below(110), rng.below(110));
                let (low, high) = super::box_round(tile);
                let cell = super::cell_of(tile);
                assert!(low.0 <= cell.0 && cell.0 <= high.0 && low.1 <= cell.1 && cell.1 <= high.1);
                assert!(high.0 - low.0 <= 4 && high.1 - low.1 <= 4, "five cells at most");
                assert_eq!((low.0, low.1), (cell.0.saturating_sub(2), cell.1.saturating_sub(2)));
                let want: u32 = stood
                    .iter()
                    .filter(|(owner, c, _)| {
                        *owner != player
                            && world.at_war(player, *owner)
                            && (low.0..=high.0).contains(&c.0)
                            && (low.1..=high.1).contains(&c.1)
                    })
                    .map(|(_, _, threat)| *threat)
                    .sum();
                assert_eq!(
                    super::hostile_in_box(&world, (player, false), low, high),
                    want,
                    "seed {seed}"
                );
                let own: u32 = stood
                    .iter()
                    .filter(|(owner, c, _)| *owner == player && *c == cell)
                    .map(|(_, _, threat)| *threat)
                    .sum();
                assert_eq!(super::player_at(&world, player, cell), own, "seed {seed}");
                assert_eq!(cell, (tile.0 / 9, tile.1 / 9));
            }
        }
    }
}

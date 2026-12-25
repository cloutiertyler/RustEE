//! The placement test's threat, hill and Airport keep-outs (`PlacementTest` 004686e0), and the
//! threat test the gatherer searches ask too, read in the decompilation and the disassembly of
//! the user's `Empire Earth.exe` (`notes/computer_players.md` 3.3.15).
//!
//! - **The threat test** (`IsResourceSiteThreatened` 004660b9) **[sure]**: the box `d` tiles
//!   round the tile, `d` 9 (the influence grid's cell, `DAT_00918e20 + 8`) unless the map is an
//!   island map (`+0x181730` bit 0) of height at most 42 (`+0x1816f4`, `Map::dimensions`; not
//!   the grid's side, the width and height summed), where `d` is 1. When the
//!   hostile influence over the box's cells (the box divided by 9, truncated toward zero;
//!   `FUN_004a0651(player, cells, 1)`, the world's slot counted) is above 0, the units of the
//!   map's region cells that hold the box (`FUN_00469440` → `FUN_0046a644`: the box divided by 3,
//!   the low corner held at 0, every unit of every cell, sorted and made unique) are listed;
//!   those of the player (`+0x18`) are erased, then those whose attack (`stats+0xd8`) is 0.0 or
//!   whose target-scan countdown (`+0x2ac`) is above 60000; any left threaten the tile. So any
//!   armed unit of another player, an ally's or the world's among them, threatens a tile when
//!   an enemy's influence is near: the influence gates the list, the list is not filtered by
//!   stance.
//! - **The zone** (`GetChokePointAt_004257c2`, skipped on an island map) **[sure]**: the
//!   continent at the tile, when land, lists its choke points; one holding the tile refuses it
//!   (`crate::choke_points`, the tile's choke point label).
//! - **The hill** (`GetHillAt_00425d38`) **[sure]**: the continent at the tile (`0041c537`)
//!   lists its hills (`+0xac`, ids into the manager's `+0x90`); a hill whose area holds the tile
//!   (`FUN_0040dd2e`: its hull and its point set, which hold exactly its tiles) is found. So a
//!   strict test refuses every tile of a hill (`game::continents`, the tile's hill label).
//! - **The Airport's keep-out** (`FUN_00467e9f`, only while the unit manager holds an Airport,
//!   `FUN_0048f885(0x42)` on `+0x134 → +0x44`) **[sure, disassembled at 00467e9f..00467ff2]**:
//!   the point `(x + size / 2, y + size / 2)` (signed halving); `h` the runway piece's footprint
//!   (`DAT_00941c60 + 0x58c`) times 0.5 rounded (`fmul`, `fstp dword`, `fistp`); the limit
//!   `(h + 2.0)²` stored as an `f32` (`DAT_00825784`). For each of the player's Airports
//!   (`FUN_006363cd(0x42)`), the last unit of its chain (`+0x1d0` followed to the end, its far
//!   runway piece) and the Airport's layout (`+0x26c`) give the runway's end: +y `(px + h,
//!   py + n)`, −y `(px + h, py)`, +x `(px + n, py + h)`, −x `(px, py + h)`, `n` the piece's
//!   footprint and `(px, py)` the piece's tile. The tile is kept out when the squared distance
//!   (`FUN_00409914`, an integer loaded with `fild`) is at most the limit.
//!
//! Stand-ins, each marked: an Airport with no chain, which the original would dereference as
//! null, keeps nothing out **[port]**. The Airports are the player's unit list's
//! (`FUN_006363cd(0x42, player)` walks `player+0x450` from its head, by object id `+0x4b8`)
//! **[sure, read 2026-12-03]**: a dead Airport counts until it is deleted, and one made in the
//! tick only from the tick's end (`crate::owner_lists`).

use super::centers::object_tile;
use crate::world::World;

/// The influence grid's cell (`DAT_00918e20 + 8`), the threat test's reach on most maps.
const THREAT_REACH: i32 = super::influence::CELL_TILES as i32;
/// The threat test's reach on a small island map.
const SMALL_ISLAND_REACH: i32 = 1;
/// The largest map height the small island reach applies to (`+0x1816f4 <= 0x2a`): a Tiny
/// random map's, 42 (`FUN_00524e1f`).
const SMALL_ISLAND_HEIGHT_MAX: u32 = 0x2a;
/// A unit whose target-scan countdown is above this does not threaten (`+0x2ac`).
const SCAN_MILLISECONDS_MAX: i32 = 60_000;
/// The Airport keep-out's radius (`DAT_00825784` = 2.0).
const RUNWAY_RADIUS: f32 = 2.0;
/// The longest chain the keep-out walks: an Airport and its pieces, with room to spare.
const CHAIN_MAX: u32 = 8;
const _: () = assert!(THREAT_REACH == 9, "the influence grid's nine-tile cells");

/// `IsResourceSiteThreatened` (004660b9) for `player` at `tile` (an anchor tile; `island` the
/// map's island bit): whether an armed unit of another player stands in the region cells round
/// the tile while a hostile influence lies in its influence cells.
pub(super) fn threatened(world: &World<'_>, player: u8, tile: (i32, i32), island: bool) -> bool {
    // The map's height (`+0x1816f4`), not the grid's side, which is the width and height summed.
    let height = world.map().dimensions().1;
    let reach =
        if island && height <= SMALL_ISLAND_HEIGHT_MAX { SMALL_ISLAND_REACH } else { THREAT_REACH };
    let (low, high) = ((tile.0 - reach, tile.1 - reach), (tile.0 + reach, tile.1 + reach));
    let cell = super::influence::CELL_TILES as i32;
    // `idiv`: toward zero, so a box reaching below the map takes cell 0 (or −1 at tile 0).
    let cells = ((low.0 / cell, low.1 / cell), (high.0 / cell, high.1 / cell));
    if !super::influence::any_hostile_in_cells(world, (player, true), cells.0, cells.1) {
        return false;
    }
    // A dead unit stays in its region cell until it is deleted (class slot 36 from
    // `ReleaseUnitAndInfluence_00559db2`, nothing from its `Kill`), and neither the search
    // (00469440) nor the two tests after it ask for hit points: an armed body threatens too.
    // A wide building is in every cell it touches, so an armed one threatens from any.
    let armed = |unit: &crate::units::Unit| {
        unit.owner != player
            && world.kind(unit.owner, unit.class).attack != 0.0
            && unit.scan_milliseconds <= SCAN_MILLISECONDS_MAX
    };
    assert!(low.0 <= tile.0 && tile.0 <= high.0, "the box holds the tile");
    assert!(low.1 <= tile.1 && tile.1 <= high.1, "the box holds the tile");
    world.any_in_region_cells(low, high, armed)
}

/// `GetChokePointAt_004257c2`: whether `tile` lies in a choke point of a land continent.
pub(super) fn in_choke_point(world: &World<'_>, tile: (u32, u32)) -> bool {
    let id = world.choke_point_at(tile);
    assert!(id == 0 || world.choke_points().get(id).is_some(), "a live choke point");
    assert!(id == 0 || world.area_at(tile) != 0, "a choke point lies in an area");
    id != 0
}

/// `GetHillAt_00425d38`: whether `tile` lies on a hill (its continent's hill list, a hill
/// whose tiles hold it).
pub(super) fn on_hill(world: &World<'_>, tile: (u32, u32)) -> bool {
    let hill = world.map().hill(tile.0, tile.1);
    assert!(hill == 0 || tile.0 < world.map().side(), "a hill lies on the map");
    assert!(hill == 0 || world.area_at(tile) != 0, "a hill lies in an area");
    hill != 0
}

/// `FUN_00467e9f(x, y, size, 2.0)`: whether the middle of the `size` footprint at `tile` lies
/// within the keep-out of the far end of one of `player`'s Airports' runways, those its list
/// holds (`CountPlayerObjectsOfClass_006363cd`): one given away this tick still counts.
pub(super) fn near_runway_end(world: &World<'_>, player: u8, tile: (u32, u32), size: u32) -> bool {
    use crate::behavior::airports::layout;
    // Asked of every tile a search tries, and most players have no Airport.
    if !world.airports().any(|(_, airport)| airport.owner == player || airport.rebuilt) {
        return false;
    }
    let piece_class = usize::from(crate::runway_pieces::RUNWAY_PIECE);
    let Some(piece) = world.rules.classes.get(piece_class).map(|c| c.tile_size) else {
        return false;
    };
    let piece = i32::try_from(piece.clamp(1, 16)).expect("small");
    #[allow(clippy::cast_precision_loss, reason = "a footprint of at most 16")]
    let half = crate::scalar::round_ties_even(piece as f32 * 0.5);
    #[allow(clippy::cast_precision_loss, reason = "a small sum")]
    let limit = {
        let reach = half as f32 + RUNWAY_RADIUS;
        reach * reach
    };
    let middle = |at: u32| i32::try_from(at).expect("a tile") + i32::try_from(size / 2).expect("");
    let point = (middle(tile.0), middle(tile.1));
    let mut near = false;
    for (class, airport) in world.listed_classes(player) {
        if near || class != crate::runway_ground::AIRPORT {
            continue;
        }
        let first = world.index_of(airport.id).and_then(|index| world.chain_next(index));
        let Some(mut last) = first else { continue };
        for _ in 0..CHAIN_MAX {
            let Some(next) = world.chain_next(last) else { break };
            last = next;
        }
        let end = object_tile(world, &world.units()[crate::map::index(last)]);
        let end = match world.runway(airport).1 {
            layout::NORTH => (end.0 + half, end.1 + piece),
            layout::SOUTH => (end.0 + half, end.1),
            layout::EAST => (end.0 + piece, end.1 + half),
            _ => (end.0, end.1 + half),
        };
        #[allow(clippy::cast_precision_loss, reason = "the original's fild of the distance")]
        let squared = super::centers::squared(point, end) as f32;
        near = squared <= limit;
    }
    assert!(limit >= RUNWAY_RADIUS * RUNWAY_RADIUS, "at least the radius");
    assert!(half >= 0 && half <= piece, "half a piece");
    near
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

    /// Nothing is built by the far end of a runway, here tile (16, 13), for the player whose
    /// list holds its Airport: one given away while the tick runs is on its old owner's until
    /// the tick's end (00467e9f asks 006363cd).
    #[test]
    fn a_runway_s_end_is_kept_clear_for_the_list_that_holds_it() {
        use crate::runway_ground::AIRPORT;
        use crate::runway_pieces::RUNWAY_PIECE;
        let mut fixture = Fixture::sized(12);
        fixture.players = 3;
        fixture.classes.resize(usize::from(RUNWAY_PIECE) + 1, crate::classes::Class::default());
        for class in [AIRPORT, RUNWAY_PIECE] {
            fixture.classes[usize::from(class)] = crate::classes::Class {
                present: true,
                hit_points: 100,
                tile_size: 2,
                unit_class: 2,
                ..Default::default()
            };
        }
        fixture.classes[usize::from(AIRPORT)].airport = true;
        let mut world = fixture.world(3);
        let airport = world.spawn(1, AIRPORT, 9.0, 13.0, None).unwrap();
        let kept = |world: &crate::world::World<'_>, tile: (u32, u32)| {
            [1u8, 2].map(|player| super::near_runway_end(world, player, tile, 1))
        };
        assert_eq!(kept(&world, (16, 13)), [true, false], "its owner's");
        assert_eq!(kept(&world, (4, 4)), [false, false], "far from the end");
        let index = world.index_of(airport).unwrap();
        world.added.ticking = true;
        world.set_owner(index, 2);
        assert_eq!(kept(&world, (16, 13)), [true, false], "on the old owner's list still");
        world.added.ticking = false;
        world.flush_additions();
        assert_eq!(kept(&world, (16, 13)), [false, true], "the new owner's");
    }

    /// The threat test as 004660b9 reads it on a 48-tile map: player 2's armed soldier at war
    /// with player 1 threatens the tiles whose nine-tile box reaches its cell; far off, or once
    /// it is at peace, it threatens nothing; an unarmed enemy alone threatens nothing even with
    /// its influence near; and an ally's armed soldier threatens while the enemy's influence is
    /// near, the list asking no stance.
    #[test]
    fn armed_units_threaten_under_hostile_influence() {
        let mut fixture = Fixture::sized(48);
        fixture.players = 4;
        fixture.classes[1].threat_value = 4;
        fixture.classes[1].attack = 5.0;
        fixture.classes.push(fixture.classes[1]);
        fixture.classes[5].attack = 0.0;
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        world.set_war(1, 3, false);
        let enemy = world.spawn(2, 1, 45.5, 48.5, None).unwrap();
        assert!(super::threatened(&world, 1, (50, 48), false), "an armed enemy near");
        assert!(super::threatened(&world, 1, (40, 40), false), "within the box");
        assert!(!super::threatened(&world, 1, (80, 48), false), "out of reach");
        assert!(!super::threatened(&world, 2, (50, 48), false), "its own player's");
        world.set_war(1, 2, false);
        assert!(!super::threatened(&world, 1, (50, 48), false), "no hostile influence");
        world.set_war(1, 2, true);
        let slot = world.units().iter().position(|u| u.id == enemy).unwrap();
        world.remove(slot as u32);
        assert!(super::threatened(&world, 1, (50, 48), false), "its body, until it is deleted");
        world.unit_mut(slot as u32).corpse = 0;
        world.delete_queued();
        world.spawn(2, 5, 45.5, 48.5, None).unwrap();
        assert!(!super::threatened(&world, 1, (50, 48), false), "an unarmed enemy");
        world.spawn(3, 1, 47.5, 47.5, None).unwrap();
        assert!(super::threatened(&world, 1, (50, 48), false), "an ally's soldier counts");
    }

    /// An armed building threatens from every region cell its footprint touches (006368f4): one
    /// on tiles 44 to 46 is in cells 14 and 15, so it threatens tile 54, whose box starts at
    /// tile 45, though its anchor lies in cell 14; tile 57's box starts at cell 16. An unarmed
    /// soldier near both gives them the hostile influence.
    #[test]
    fn an_armed_building_threatens_from_every_cell_it_touches() {
        let mut fixture = Fixture::sized(48);
        fixture.players = 3;
        assert_eq!(fixture.classes[4].tile_size, 3, "three tiles wide");
        fixture.classes[4].attack = 5.0;
        fixture.classes[1].threat_value = 4;
        fixture.classes[1].attack = 0.0;
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        world.spawn(2, 1, 56.5, 48.5, None).unwrap();
        assert!(!super::threatened(&world, 1, (54, 48), false), "nobody armed");
        let id = world.spawn(2, 4, 45.5, 48.5, None).unwrap();
        let slot = world.index_of(id).unwrap();
        assert_eq!(world.footprint_cells(slot).0, (14, 15), "two cells across");
        assert!(super::threatened(&world, 1, (54, 48), false), "from its second cell");
        assert!(!super::threatened(&world, 1, (57, 48), false), "past both");
    }

    /// A ship upgraded as its player thinks is dead in its cells until the tick's deletions, so
    /// the next player finds the ground beside it threatened all the same (004660b9 asks no hit
    /// points), by the old unit's owner, class and countdown; the new one is in no cell before
    /// the tick's end. NeoEE's game 142, tick 20,449: two citizens passed over the gold there.
    #[test]
    fn a_unit_upgraded_this_tick_still_threatens() {
        for (scan, threatens) in [(500, true), (70_000, false)] {
            let mut fixture = Fixture::sized(48);
            fixture.players = 3;
            (fixture.classes[1].threat_value, fixture.classes[1].attack) = (4, 5.0);
            fixture.classes.push(fixture.classes[1]);
            let made = u16::try_from(fixture.classes.len() - 1).unwrap();
            fixture.classes[usize::from(made)].threat_value = 7;
            let mut world = fixture.world(3);
            world.set_war(1, 2, true);
            world.spawn(2, 1, 45.5, 48.5, None).unwrap();
            world.unit_mut(0).scan_milliseconds = scan;
            let cell = (45 / 9, 48 / 9);
            let read = |world: &crate::world::World<'_>| {
                let others =
                    super::super::influence::others_in_tiles(world, 1, ((40, 44), (50, 52)));
                let holds = super::super::influence::player_at(world, 2, cell);
                (super::threatened(world, 1, (44, 47), false), others, holds)
            };
            assert_eq!(read(&world), (threatens, true, 4), "before");
            world.added.ticking = true;
            let old = world.units()[0];
            world.unit_mut(0).class = made;
            world.rebuild_as_new(0, 2, made);
            world.queue_replaced(&old, 0, true);
            world.rebuilt_afresh(0, &old);
            assert!(world.units()[0].id != old.id && world.units()[0].regioned == 0, "in no cell");
            assert_eq!(read(&world), (threatens, true, 4), "the old one's");
            assert!(!super::threatened(&world, 1, (70, 70), false), "far from it");
            world.unit_mut(0).scan_milliseconds = 500;
            world.flush_additions();
            world.added.ticking = false;
            assert_eq!(read(&world), (true, true, 7), "the new one's");
        }
    }

    /// Seeded soldiers of three players with seeded wars, attacks and scan countdowns: a tile is
    /// threatened exactly when the enemies' influence over the box's nine-tile cells is above 0
    /// and some unit of another player in the box's three-tile region cells is armed with a
    /// countdown of at most 60000.
    #[test]
    fn seeded_threats_follow_the_influence_and_the_regions() {
        for seed in 0..12u64 {
            let mut rng = crate::seeded::Seeded::new(seed + 4040);
            let mut fixture = Fixture::sized(48);
            fixture.players = 4;
            fixture.classes[1].threat_value = 2;
            fixture.classes[1].attack = 3.0;
            let mut world = fixture.world(3);
            for (a, b) in [(1u8, 2u8), (1, 3), (2, 3)] {
                world.set_war(a, b, rng.below(2) == 0);
            }
            let mut stood = std::vec::Vec::new();
            for _ in 0..12 {
                let owner = 1 + rng.below(3) as u8;
                let at = (14.5 + rng.below(70) as f32, 14.5 + rng.below(70) as f32);
                if let Ok(id) = world.spawn(owner, 1, at.0, at.1, None) {
                    let scan = if rng.below(4) == 0 { 70_000 } else { 500 };
                    let slot = world.units().iter().position(|u| u.id == id).unwrap();
                    world.unit_mut(slot as u32).scan_milliseconds = scan;
                    stood.push((owner, (at.0 as i32, at.1 as i32), scan));
                }
            }
            for _ in 0..16 {
                let player = 1 + rng.below(3) as u8;
                let tile = (rng.below(110) as i32, rng.below(110) as i32);
                let (lo, hi) = ((tile.0 - 9, tile.1 - 9), (tile.0 + 9, tile.1 + 9));
                let influence = stood.iter().any(|(owner, at, _)| {
                    *owner != player
                        && world.at_war(player, *owner)
                        && (lo.0 / 9..=hi.0 / 9).contains(&(at.0 / 9))
                        && (lo.1 / 9..=hi.1 / 9).contains(&(at.1 / 9))
                });
                let armed = stood.iter().any(|(owner, at, scan)| {
                    *owner != player
                        && *scan <= 60_000
                        && ((lo.0 / 3).max(0)..=hi.0 / 3).contains(&(at.0 / 3))
                        && ((lo.1 / 3).max(0)..=hi.1 / 3).contains(&(at.1 / 3))
                });
                let want = influence && armed;
                assert_eq!(super::threatened(&world, player, tile, false), want, "seed {seed}");
            }
        }
    }

    /// The small island reach: on an island map of height 42 (or less, `+0x1816f4`) the box is
    /// a tile round the tile, so a soldier four tiles off no longer threatens; off an island map
    /// it does. The height alone counts, not the grid's side (the width and height summed): a
    /// Tiny map is 42 by 42, a grid of 84, and looks a tile round; a map of height 43 looks nine.
    #[test]
    fn a_small_island_map_looks_a_tile_round() {
        for half in [21u32, 42, 43] {
            let mut fixture = Fixture::sized(half);
            fixture.players = 3;
            fixture.classes[1].threat_value = 4;
            fixture.classes[1].attack = 5.0;
            let mut world = fixture.world(3);
            assert_eq!(world.map().dimensions(), (half, half), "a square map");
            world.set_war(1, 2, true);
            world.spawn(2, 1, 24.5, 20.5, None).unwrap();
            let small = half <= 42;
            assert!(super::threatened(&world, 1, (20, 20), false), "nine tiles round");
            assert_eq!(super::threatened(&world, 1, (20, 20), true), !small, "{half}");
            assert!(super::threatened(&world, 1, (24, 21), true), "its own region cell");
        }
    }
}

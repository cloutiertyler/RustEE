//! The anti-aircraft search (`FindAntiAircraftSite` 004665a0, `notes/computer_players.md`
//! 3.3.13): where the build manager puts an AA gun or an AA missile tower.
//!
//! - **Covered** (`FUN_00465185`): a point is covered when one of the player's objects of the
//!   epoch's anti-aircraft class (`FUN_0046d1dd`: 0x91 in epochs 9 to 11, 0x93 in 12 and 13)
//!   has its tile within the class's range of it, squared (`FUN_0048d795`, the tile's squared
//!   distance at most the range squared).
//! - **The ring search** (`FUN_0046643b`, `FUN_0046646b`): from a building's footprint, the
//!   ring just outside it with its corners (`EEGetSquareBlockRing` with its first flag), then
//!   the ring outside that, as many rings as the range rounded; in each, in ring order, the
//!   first tile where the placement test passes for the class with its footprint grown by one
//!   (`PlacementTest_004686e0(body, class, tile, size + 1, 0, 1)`: unspaced, strict; an AA
//!   class stands on any land and needs no edge) is the site.
//! - **The passes**: each of the player's Capitols in its list, the first not covered whose ring
//!   search answers; then each of its units whose tech is a wonder's (tech kind 4), in the
//!   player's unit list order, the same.
//!
//! - **The third pass** **[sure, disassembled]**: each of the player's buildings in its list's
//!   order, but anti-aircraft and wall pieces (`class+0x612`), joins the first square holding
//!   its tile (`FUN_004694f3`, the edges counting), or founds one reaching half the class's
//!   range rounded each way from it, its low sides held at 0 (`FUN_0041da0d`). The squares,
//!   most buildings first (`FUN_00469531`, the library sort), are tried in turn: the tile half
//!   a range in from the low corner, when not covered, is the block of one the rings grow from.
//!   Every answer is the search's, and with none there is no site.
//!
//! The Airport's search (`FindAirportSite` 00466235) is here too: square rings 5 to 99 around
//! the base (`FUN_00633338`), the Airport and a runway of four pieces, then of three, turned
//! toward the map's centre, as one rectangle through `CanPlaceBuildingOnRect`.

use super::Computer;
use crate::world::World;

/// The AA gun and the AA missile tower.
const AA_GUN: u16 = 0x91;
const AA_MISSILE: u16 = 0x93;
/// The tech kind of a wonder.
const WONDER_KIND: i32 = 4;
/// The most rings the search walks (port-only bound: a range of 64 tiles).
const RINGS_MAX: i32 = 64;
/// The squares the third pass makes (port-only bound: the original's vector grows).
const SQUARES_MAX: usize = 1024;
/// The ring tiles of the largest block the search reaches.
const RING_TILES_MAX: usize = 4 * (16 + 2 * RINGS_MAX as usize) + 4;

/// The epoch's anti-aircraft class (`FUN_0046d1dd`), if any.
pub(super) fn anti_aircraft_class(epoch: u8) -> Option<u16> {
    let class = match epoch {
        9..=11 => Some(AA_GUN),
        12..=13 => Some(AA_MISSILE),
        _ => None,
    };
    assert!(class.is_none() || epoch >= 9, "from epoch 9");
    assert!(class.is_none_or(|c| c == AA_GUN || c == AA_MISSILE), "an AA class");
    class
}

/// The ring just outside a `size` block at `corner`, with its corners, in `EEGetBlockRing`'s
/// order: the side columns row by row, the rows column by column, then the four corners.
fn block_ring((x, y): (i32, i32), size: i32, ring: &mut [(i32, i32); RING_TILES_MAX]) -> usize {
    assert!((1..=16 + 2 * RINGS_MAX).contains(&size), "a block the search reaches");
    let mut count = 0usize;
    for row in y..y + size {
        ring[count] = (x - 1, row);
        ring[count + 1] = (x + size, row);
        count += 2;
    }
    for column in x..x + size {
        ring[count] = (column, y - 1);
        ring[count + 1] = (column, y + size);
        count += 2;
    }
    for corner in [(x - 1, y - 1), (x - 1, y + size), (x + size, y - 1), (x + size, y + size)] {
        ring[count] = corner;
        count += 1;
    }
    assert!(count == 4 * usize::try_from(size).expect("positive") + 4, "the whole ring");
    count
}

impl super::Computers<'_> {
    /// `FindAntiAircraftSite` (004665a0) for `class`: the Capitols' pass, the wonders', then the
    /// grouped buildings'. `None` when none answers.
    pub(super) fn anti_aircraft_site(
        &self,
        computer: &Computer,
        world: &World<'_>,
        class: u16,
    ) -> Option<(u16, u16)> {
        use crate::garrison::CAPITOL;
        let player = computer.player;
        // No walk of the list asks whether the building stands: a body counts until deleted, and
        // so does one replaced this tick, under its old class (`World::listed_classes`).
        let listed = || world.listed_classes(player);
        for (_, capitol) in listed().filter(|(class, _)| *class == CAPITOL) {
            if let Some(site) = self.guard_site(world, (player, class), capitol) {
                return Some(site);
            }
        }
        let wonder = |(class, _): &(u16, &crate::units::Unit)| {
            let tech = world.rules.classes.get(usize::from(*class)).map(|c| c.tech_id);
            tech.and_then(|id| crate::techs::find(world.rules.techs, id))
                .is_some_and(|t| t.kind == WONDER_KIND)
        };
        for (_, building) in listed().filter(wonder) {
            if let Some(site) = self.guard_site(world, (player, class), building) {
                return Some(site);
            }
        }
        assert!(player != 0, "the world builds nothing");
        assert!(matches!(class, AA_GUN | AA_MISSILE) || class > 0, "a class to place");
        self.grouped_site(world, (player, class), listed())
    }

    /// The third pass: the buildings of `listed` grouped into squares, the most crowded first.
    fn grouped_site<'u>(
        &self,
        world: &World<'_>,
        (player, class): (u8, u16),
        listed: impl Iterator<Item = (u16, &'u crate::units::Unit)>,
    ) -> Option<(u16, u16)> {
        let half = (crate::scalar::X87::load(world.kind(player, class).range) * 0.5f32).store();
        let half = crate::scalar::round_ties_even(half).clamp(0, RINGS_MAX);
        // Each square's founding tile and its buildings.
        let mut squares = [((0i32, 0i32), 0u32); SQUARES_MAX];
        let mut count = 0usize;
        let low = |founder: (i32, i32)| ((founder.0 - half).max(0), (founder.1 - half).max(0));
        for (listed_as, unit) in listed {
            let kind = &world.rules.classes[usize::from(listed_as)];
            let counted = crate::units::is_building(kind)
                && !matches!(listed_as, AA_GUN | AA_MISSILE)
                && !world.rules.catalog.in_set(crate::repair_sites::WALL_SET, listed_as);
            if !counted {
                continue;
            }
            let tile = super::centers::object_tile(world, unit);
            let holds = |s: &&mut ((i32, i32), u32)| {
                let (x, y) = low(s.0);
                (x..=s.0.0 + half).contains(&tile.0) && (y..=s.0.1 + half).contains(&tile.1)
            };
            if let Some(square) = squares[..count].iter_mut().find(holds) {
                square.1 += 1;
            } else {
                crate::room::push("squares of buildings", &mut squares, &mut count, (tile, 1));
            }
        }
        crate::stl_sort::sort(&mut squares[..count], &|a, b| a.1 > b.1);
        let site = squares[..count].iter().find_map(|(founder, _)| {
            let (x, y) = low(*founder);
            let tile = (x + half, y + half);
            if covered(world, (player, class), tile) {
                return None;
            }
            self.ring_search(world, (player, class), (tile, 1))
        });
        assert!(squares[..count].iter().all(|s| s.1 > 0), "founded by a building");
        assert!(half >= 0, "a reach");
        site
    }

    /// One building's turn in a pass: nothing when an AA object already covers its tile, else
    /// the ring search from its footprint (`FUN_0046643b`).
    fn guard_site(
        &self,
        world: &World<'_>,
        (player, class): (u8, u16),
        building: &crate::units::Unit,
    ) -> Option<(u16, u16)> {
        let tile = super::centers::object_tile(world, building);
        if covered(world, (player, class), tile) {
            return None;
        }
        let size = i32::try_from(world.class_of(building).tile_size.clamp(1, 16)).expect("small");
        let site = self.ring_search(world, (player, class), (tile, size));
        assert!(site.is_none_or(|s| u32::from(s.0) < world.map().side()), "on the map");
        assert!(building.owner == player, "the player's own");
        site
    }

    /// `FUN_0046646b`: rings outward from the block, as many as the class's range rounded, the
    /// first tile passing the placement test with the footprint grown by one.
    fn ring_search(
        &self,
        world: &World<'_>,
        (player, class): (u8, u16),
        (corner, size): ((i32, i32), i32),
    ) -> Option<(u16, u16)> {
        let body = super::expansion::on_map(world, corner).map_or(0, |c| world.area_at(c));
        let footprint = world.rules.classes.get(usize::from(class))?.tile_size.clamp(1, 15);
        let rings = crate::scalar::round_ties_even(world.kind(player, class).range);
        let rings = rings.clamp(0, RINGS_MAX);
        let island = self.island_map();
        let mut ring = [(0i32, 0i32); RING_TILES_MAX];
        let (mut at, mut side) = (corner, size);
        for _ in 0..rings {
            let count = block_ring(at, side, &mut ring);
            (at, side) = ((at.0 - 1, at.1 - 1), side + 2);
            for tile in ring[..count].iter().copied() {
                let Some(tile) = super::expansion::on_map(world, tile) else { continue };
                let shape = (tile, footprint + 1);
                let flags = (false, true, island);
                if super::spots::placement_test(world, (player, body, class), shape, flags) {
                    return Some((u16::try_from(tile.0).ok()?, u16::try_from(tile.1).ok()?));
                }
            }
        }
        assert!(rings <= RINGS_MAX, "bounded rings");
        assert!(side >= size, "rings grow outward");
        None
    }

    /// `FindAirportSite` (00466235): the Airport's site around the base, `None` when no ring
    /// tile answers. The runway's length is tried at four pieces, then three; at each, rings 5
    /// to 99 around the base in `FUN_00633338`'s order. A tile answers when it is on the map, in
    /// the base's area record (`GetAreaRecordAtTile` 0041c537 against `GetAreaRecordAtPoint`
    /// 0042c4c2, both none counting as the same), and the rectangle of the Airport and its
    /// runway, turned toward the map's centre (`FacingTowardMapCentre_00600e64`), passes
    /// `CanPlaceBuildingOnRect` (0062e940) for the Airport; and it is not threatened
    /// (`IsResourceSiteThreatened` 004660b9, `computer::keep_outs`).
    pub(super) fn airport_site(
        &self,
        computer: &Computer,
        world: &World<'_>,
    ) -> Option<(u16, u16)> {
        let player = computer.player;
        // Round an unset base there is no site (00466235's -10000 test).
        if !world.base_set(player) {
            return None;
        }
        let size = |class: u16| world.rules.classes.get(usize::from(class)).map(|c| c.tile_size);
        let airport = i32::try_from(size(AIRPORT)?.clamp(1, 12)).expect("small");
        let runway = i32::try_from(size(RUNWAY)?.clamp(1, 4)).expect("small");
        let base = (i32::try_from(computer.base.0).ok()?, i32::try_from(computer.base.1).ok()?);
        let home = world.record_at(base);
        let side = world.map().side();
        let placer = world.placer(Some(player), false);
        let island = self.island_map();
        for pieces in [4, 3] {
            let length = airport + 2 + pieces * runway;
            for radius in AIRPORT_RING_FIRST..AIRPORT_RING_END {
                for step in 0..8 * radius {
                    let (dx, dy) = super::build::square_ring(radius, step);
                    let tile = (
                        base.0 + i32::try_from(dx).expect("a ring"),
                        base.1 + i32::try_from(dy).expect("a ring"),
                    );
                    if world.map_tile(tile).is_none() || world.record_at(tile) != home {
                        continue;
                    }
                    let on = (
                        u32::try_from(tile.0).expect("on the map"),
                        u32::try_from(tile.1).expect("on"),
                    );
                    let layout = crate::behavior::airports::runway_layout(side, on);
                    let (corner, extent) = airport_rect(layout, tile, airport, length);
                    let threatened = || super::keep_outs::threatened(world, player, tile, island);
                    if world.can_place_rect(&placer, AIRPORT, corner, extent) && !threatened() {
                        return Some((u16::try_from(tile.0).ok()?, u16::try_from(tile.1).ok()?));
                    }
                }
            }
        }
        assert!(player != 0, "the world builds nothing");
        assert!(airport >= 1 && runway >= 1, "footprints");
        None
    }
}

/// The Airport (object 0x42) and its runway piece (object 0xf0, `DAT_00941c60`).
const AIRPORT: u16 = 0x42;
const RUNWAY: u16 = 0xf0;
/// The rings the Airport's search walks: 5 to 99 (`local_1c`).
const AIRPORT_RING_FIRST: u32 = 5;
const AIRPORT_RING_END: u32 = 100;

/// The rectangle `FindAirportSite` tests at `tile` for a `layout` (00466235): `airport + 2`
/// across and `length` along the runway, from one tile before `tile`; a runway running toward
/// −y or −x starts `length − airport − 2` tiles further back. Returns the corner and the
/// width and height.
fn airport_rect(
    layout: u8,
    (x, y): (i32, i32),
    airport: i32,
    length: i32,
) -> ((i32, i32), (i32, i32)) {
    use crate::behavior::airports::layout::{EAST, NORTH, SOUTH};
    let across = airport + 2;
    assert!(length > across, "the runway is longer than the Airport is wide");
    let back = length - across;
    let rect = match layout {
        NORTH => ((x - 1, y - 1), (across, length)),
        SOUTH => ((x - 1, y - 1 - back), (across, length)),
        EAST => ((x - 1, y - 1), (length, across)),
        _ => ((x - 1 - back, y - 1), (length, across)),
    };
    assert!(layout <= crate::behavior::airports::layout::WEST, "one of four layouts");
    assert!(rect.1.0 > 0 && rect.1.1 > 0, "a rectangle");
    rect
}

/// Whether one of `player`'s objects of `class` has its tile within the class's range of
/// `tile` (`FUN_00465185`, `FUN_0048d795`).
fn covered(world: &World<'_>, (player, class): (u8, u16), tile: (i32, i32)) -> bool {
    let range = world.kind(player, class).range;
    let reach = range * range;
    #[allow(clippy::cast_precision_loss, reason = "the original's fild of the distance")]
    let near = world.listed_classes(player).any(|(listed, u)| {
        listed == class
            && super::centers::squared(super::centers::object_tile(world, u), tile) as f32 <= reach
    });
    assert!(reach >= 0.0 || reach.is_nan(), "a square");
    assert!(player != 0, "the world builds nothing");
    near
}

#[cfg(test)]
mod tests {
    /// The third pass: with no Capitol nor wonder, the buildings group into squares of half the
    /// gun's range (4) each way round the first met in the player's list; the square of two
    /// halls is tried before the lone Settlement's, whatever the list's order, and the gun goes
    /// to the first ring round the square's founder that takes it. With a gun covering the
    /// halls the Settlement's square answers, and with both covered nothing does.
    #[test]
    fn the_crowded_square_is_guarded_first() {
        use super::super::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.classes[4].unit_class = 2;
        let hall = fixture.classes[4];
        fixture.classes.resize(0x94, crate::classes::Class::default());
        fixture.classes[0x2b] = hall;
        fixture.classes[usize::from(super::AA_GUN)] =
            crate::classes::Class { tile_size: 1, range: 8.0, ..hall };
        let mut world = fixture.world(3);
        // The first think explores the whole map for a computer player.
        (1..4).for_each(|p| world.set_sees_all(p, true));
        world.analyze_map();
        world.spawn(1, 0x2b, 46.5, 32.5, None).unwrap();
        world.spawn(1, 4, 20.5, 32.5, None).unwrap();
        world.spawn(1, 4, 20.5, 35.5, None).unwrap();
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        let computer = computers.computer(&world, 1);
        let near = |site: Option<(u16, u16)>, at: (i32, i32)| {
            let (x, y) = site.expect("a site");
            (i32::from(x) - at.0).abs().max((i32::from(y) - at.1).abs()) <= 8
        };
        let first = computers.anti_aircraft_site(&computer, &world, super::AA_GUN);
        assert!(near(first, (20, 33)), "by the two halls: {first:?}");
        world.spawn(1, super::AA_GUN, 24.5, 33.5, None).unwrap();
        let second = computers.anti_aircraft_site(&computer, &world, super::AA_GUN);
        assert!(near(second, (46, 32)), "by the Settlement: {second:?}");
        world.spawn(1, super::AA_GUN, 42.5, 33.5, None).unwrap();
        let third = computers.anti_aircraft_site(&computer, &world, super::AA_GUN);
        assert_eq!(third, None, "all covered");
    }

    /// A building given away while the tick runs is on its old owner's list until its end, so it
    /// is still guarded for that player and not yet for the new one (004665a0 asks the list).
    #[test]
    fn a_building_given_away_is_guarded_until_the_tick_ends() {
        use super::super::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.classes[4].unit_class = 2;
        let hall = fixture.classes[4];
        fixture.classes.resize(0x94, crate::classes::Class::default());
        fixture.classes[usize::from(super::AA_GUN)] =
            crate::classes::Class { tile_size: 1, range: 8.0, ..hall };
        fixture.players = 3;
        let mut world = fixture.world(3);
        (1..3).for_each(|p| world.set_sees_all(p, true));
        world.analyze_map();
        let given = world.spawn(1, 4, 20.5, 32.5, None).unwrap();
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let computers = Computers::new(&world, 0b110, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        let guarded = |world: &crate::world::World<'_>| {
            [1u8, 2].map(|player| {
                let computer = computers.computer(world, player);
                computers.anti_aircraft_site(&computer, world, super::AA_GUN).is_some()
            })
        };
        assert_eq!(guarded(&world), [true, false], "player 1's hall");
        let index = world.index_of(given).unwrap();
        world.added.ticking = true;
        world.set_owner(index, 2);
        assert_eq!(guarded(&world), [true, false], "on the old owner's list still");
        world.added.ticking = false;
        world.flush_additions();
        assert_eq!(guarded(&world), [false, true], "the new owner's");
    }

    /// The epoch's anti-aircraft class (`FUN_0046d1dd`): none before epoch 9, the AA gun in 9
    /// to 11, the AA missile tower in 12 and 13, none after.
    #[test]
    fn the_epoch_names_the_anti_aircraft_class() {
        let classes: [Option<u16>; 15] =
            core::array::from_fn(|e| super::anti_aircraft_class(u8::try_from(e).unwrap()));
        assert_eq!(classes[8], None);
        assert_eq!(classes[9], Some(0x91));
        assert_eq!(classes[11], Some(0x91));
        assert_eq!(classes[12], Some(0x93));
        assert_eq!(classes[13], Some(0x93));
        assert_eq!(classes[14], None);
    }

    /// The rectangle per layout (00466235's four cases), for an Airport 3 across and a runway
    /// of four 2-tile pieces (length 13): toward +y and +x from the tile before it; toward −y
    /// and −x moved back by the length less the width, so their last row or column is the tile's
    /// plus the Airport's size.
    #[test]
    fn the_airport_rectangle_turns_with_the_runway() {
        use crate::behavior::airports::layout::{EAST, NORTH, SOUTH, WEST};
        let rect = |layout| super::airport_rect(layout, (30, 40), 3, 3 + 2 + 4 * 2);
        assert_eq!(rect(NORTH), ((29, 39), (5, 13)));
        assert_eq!(rect(SOUTH), ((29, 31), (5, 13)));
        assert_eq!(rect(EAST), ((29, 39), (13, 5)));
        assert_eq!(rect(WEST), ((21, 39), (13, 5)));
        let ((_, y), (_, h)) = rect(SOUTH);
        assert_eq!(y + h - 1, 40 + 3, "the last row the tile's plus the Airport's size");
    }
}

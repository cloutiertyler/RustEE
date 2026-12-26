//! The runway pieces an airport made in play lays beyond itself (`notes/world.md` 5.2.2).
//!
//! `PlaceAirportPieces_0061f0de` runs from both of the class factory's tile slots
//! (`CreateUnitAtTile` 0061ed60, `CreateUnit` 0061eb9d) for an Airport (object 0x42), after the
//! airport is queued for the world and its strip is levelled (`crate::runway_ground`). With `n`
//! the Airport class's footprint (`+0x58c`), `(x, y)` the airport's tile (`+0x1c`, `+0x20`) and
//! its layout (`+0x26c`), it makes three units of the runway class (`DAT_00941c60`, object 240,
//! "Airport Runway", a building of unit class 2 with 99,000 hit points and a sight of 3) through
//! the class's slot 12 at the tiles `n`, `2n` and `3n` along the layout: +y, −y, +x or −x. Each
//! takes the airport's owner and its foundation flag (slot 12's fourth argument, which slot 25
//! makes the waiting byte `+0x345`) and is queued after the unit before it. Then
//! `SetContainer_005f0533` chains them, read from the disassembly (0061f263..0061f27b): the third
//! piece follows the second, the second the first, the first the airport, so the airport heads a
//! chain of four (`crate::chains`). Each piece is given the airport's layout.
//!
//! Being units made by the factory, each draws its bob phase (`crate::factory`), levels the ground
//! under its own footprint (which changes nothing after the strip unless the strip lies under
//! water), takes its owner's next serial in the order made, sees (or, a foundation, does not) and
//! adds its hit points and tile to the checksum (`crate::parity`).
//!
//! What the chain does to them later is the chain's: they fall and rot with the airport
//! (`World::kill_as`), and a foundation's pieces follow its
//! construction:
//!
//! - **Laid.** `CreateBuildingFoundation_0062ef8a` sets the site's hit points to 1
//!   (`SetHitPoints_00616f30`), and for an Airport walks the chain (`+0x1d0`) setting each piece's
//!   to 1 too.
//! - **Begun.** The build step that first takes the site to 2 hit points (`EEUGBuildRepair`
//!   0060d7a5) clears the site's waiting byte (slot 25(0)), then for each part after it sets 2 hit
//!   points, slot 25(0) and `PartFinished` (005ec237, its footprint's sight), and last the site's
//!   own `PartFinished`.
//! - **Finished.** `SetConstructionFinished_005eff65(1, 1, 1)` walks the chain from the site: each
//!   unit not yet finished takes its footprint's sight up, is marked finished, lays its disk down
//!   and is gained by its owner (`OnUnitGained`). Then `BuildingRepaired` (0060bd19) sets each part
//!   after the site to its full hit points (`+0x144` of its stats).
//!
//! The scenario loader never calls `0061f0de`: a file's airports bring their pieces as units of
//! the file, already chained.

use crate::runway_ground::AIRPORT;
use crate::units::{SpawnError, Unit};
use crate::world::World;

/// The runway piece's class (`dbobjects` 240, `DAT_00941c60`).
pub const RUNWAY_PIECE: u16 = 240;
/// The pieces `PlaceAirportPieces_0061f0de` makes for each airport made in play.
pub const RUNWAY_PIECES: u32 = 3;
/// The hit points a part is set to as its site begins (`0060d7a5`'s `SetHitPoints(2)`).
const BEGUN_HIT_POINTS: u32 = 2;
/// The longest chain these walks follow: an airport and its three pieces, with room to spare.
const CHAIN_MAX: u32 = 8;

const _: () = assert!(RUNWAY_PIECES + 1 < CHAIN_MAX, "an airport's chain fits the walk");

/// The tile of piece `piece` (1 to 3) of an airport on `tile` with a footprint `size` tiles
/// square and layout `direction`, or `None` when it lies below the grid's first row or column.
pub(crate) fn piece_tile(
    direction: u8,
    tile: (u32, u32),
    size: u32,
    piece: u32,
) -> Option<(u32, u32)> {
    use crate::behavior::airports::layout;
    assert!((1..=RUNWAY_PIECES).contains(&piece), "one of the three pieces");
    assert!((1..=16).contains(&size), "a bounded footprint");
    let step = piece * size;
    let found = match direction {
        layout::NORTH => Some((tile.0, tile.1 + step)),
        layout::SOUTH => tile.1.checked_sub(step).map(|y| (tile.0, y)),
        layout::EAST => Some((tile.0 + step, tile.1)),
        _ => tile.0.checked_sub(step).map(|x| (x, tile.1)),
    };
    assert!(direction <= layout::WEST, "one of four layouts");
    found
}

impl World<'_> {
    /// `PlaceAirportPieces_0061f0de`'s pieces for unit `airport`, an Airport just made in play
    /// (its strip already levelled): three units of [`RUNWAY_PIECE`] for its owner, foundations
    /// with one hit point each when `foundation`, `made` by the factory or not, chained after the
    /// airport. A piece the world cannot make (the class absent from the rules, or a tile off the
    /// grid) still takes its serial, so the units made after it keep the original's ids. Returns
    /// the pieces made.
    pub(crate) fn place_runway_pieces(
        &mut self,
        airport: u32,
        foundation: bool,
        made: bool,
    ) -> u32 {
        let head = self.units[crate::map::index(airport)];
        if head.class != AIRPORT || head.held {
            return 0;
        }
        let size = self.class_of(&head).tile_size.clamp(1, 16);
        let anchor = head.corner(size);
        let direction = crate::behavior::airports::runway_layout(self.map.side(), anchor);
        let piece_size = self
            .rules
            .classes
            .get(usize::from(RUNWAY_PIECE))
            .filter(|c| c.present)
            .map_or(1, |c| c.tile_size.clamp(1, 16));
        let half = piece_size as f32 * 0.5;
        let mut before = airport;
        let mut made_count = 0u32;
        for piece in 1..=RUNWAY_PIECES {
            let tile = piece_tile(direction, anchor, size, piece);
            let spawned = tile.map_or(Err(SpawnError::OffMap), |(x, y)| {
                let center = (x as f32 + half, y as f32 + half);
                let hit_points = foundation.then_some(1);
                // Each piece is placed on the world's list from the one before it, the first
                // from the airport (`crate::unit_list`).
                self.with_list_hint(before, |world| {
                    world.spawn_as(head.owner, RUNWAY_PIECE, Some(center), hit_points, {
                        (None, !foundation, made, true)
                    })
                })
            });
            let Ok(id) = spawned else {
                self.reserve_serials(head.owner, 1);
                continue;
            };
            let index = self.index_of(id).expect("just made");
            // Made unpaid (`+0x338`, 005ed062), and never paid for: only the airport is, as it is
            // laid. Finishing pays (005f005f).
            self.units[crate::map::index(index)].unpaid = foundation;
            self.set_container(index, Some(before));
            before = index;
            made_count += 1;
        }
        assert!(made_count <= RUNWAY_PIECES, "three pieces at most");
        assert!(made_count == 0 || self.units[crate::map::index(airport)].next != 0, "chained");
        made_count
    }

    /// The layout a file keeps for `unit` (`+0x26c`): an Airport's own, and each of its pieces
    /// the same (`PlaceAirportPieces_0061f0de`); 0 for any other unit. The original reads its
    /// runway from there, so a file with 0 for every Airport would run them all toward +y.
    pub fn saved_runway(&self, unit: &Unit) -> u32 {
        if unit.class != AIRPORT && unit.class != RUNWAY_PIECE {
            return 0;
        }
        let head = self
            .index_of(unit.id)
            .map_or(*unit, |at| self.units[crate::map::index(self.chain_head(at))]);
        let layout = self.runway_layout(&head).map_or(0, u32::from);
        assert!(layout <= 3, "one of four layouts");
        assert!(head.class == AIRPORT || layout == 0, "an Airport's");
        layout
    }

    /// An Airport `airport` that changed hands in place ([`World::set_owner`]) gets the pieces
    /// its replacement would. `ChangeUnitOwner_00638670` builds the airport anew for its new
    /// owner (`ReplaceUnitForNewOwner_0062f2e5` → `CreateUnitAtTile` 0061ed60), which levels the
    /// strip again and lays three new pieces (0061f0de) for the new owner, foundations when the
    /// old airport was waiting: `ReplaceUnitForNewOwner` passes the old unit's slot 22 (005f3487,
    /// its byte `+0x345`, [`crate::sight::waiting_to_begin`]) as `CreateUnitAtTile`'s fifth
    /// argument, which goes to both the new unit's `virtual_25` and `PlaceAirportPieces`;
    /// `CopyFrom` (005e979b) copies no chain link. Then the old airport is killed without a body (slot 24 with `(0, 0, 1)`), and its
    /// Dead queues its chain, the old pieces, for delete. Returns the old pieces
    /// and their count: they leave their owner's towns once the airport has
    /// ([`World::given_away`]).
    pub(crate) fn replace_runway_pieces(
        &mut self,
        airport: u32,
    ) -> ([u32; CHAIN_MAX as usize], u32) {
        let head = self.units[crate::map::index(airport)];
        if head.class != AIRPORT || head.held || !head.alive {
            return ([0; CHAIN_MAX as usize], 0);
        }
        let mut old = [0u32; CHAIN_MAX as usize];
        let mut count = 0usize;
        let mut at = airport;
        for _ in 0..CHAIN_MAX {
            let Some(next) = self.chain_next(at) else { break };
            at = next;
            old[count] = next;
            count += 1;
        }
        for &piece in &old[..count] {
            let part = self.units[crate::map::index(piece)];
            if part.alive {
                self.units[crate::map::index(piece)].hit_points = 0;
                self.kill_alone_as(piece, crate::units::Killed::HandedPiece);
            } else if part.hit_points > 0 {
                // The old airport's Kill goes down its chain and asks only for hit points
                // (005ed46b), so a dead piece that builders raised dies with it for its old
                // owner, whom it kept in the game.
                self.killed_again(piece, crate::units::Killed::HandedPiece);
            }
        }
        // Only now does the first piece leave the airport: each dies with the one before it still
        // named (`+0x1cc`), so none is taken off the count that keeps the old owner in, where
        // none was added (`crate::keep_alive`).
        if let Some(&first) = old[..count].first() {
            self.set_container(first, None);
        }
        let center = (head.x, head.y);
        self.level_runway(head.class, center);
        let made = self.place_runway_pieces(airport, crate::sight::waiting_to_begin(&head), true);
        assert!(count < CHAIN_MAX as usize, "a bounded chain");
        assert!(made == 0 || self.chain_next(airport).is_some(), "the new pieces follow it");
        (old, u32::try_from(count).expect("a bounded chain"))
    }

    /// The parts after site `site` as it begins (`EEUGBuildRepair` 0060d7a5): each part still
    /// waiting takes 2 hit points, stops waiting and lays its footprint's sight down
    /// (`PartFinished` 005ec237), in chain order. The walk (0060d980) asks no part whether it
    /// lives: a piece destroyed before the site was begun lies there with 2 hit points until its
    /// body goes, dead all the same. Returns the parts begun.
    pub(crate) fn begin_parts(&mut self, site: u32) -> u32 {
        let mut at = site;
        let mut begun = 0u32;
        for _ in 0..CHAIN_MAX {
            let Some(next) = self.chain_next(at) else { break };
            at = next;
            let blocked = self.blocker_of(at);
            let part = &mut self.units[crate::map::index(at)];
            if !part.foundation || part.begun {
                continue;
            }
            part.hit_points = BEGUN_HIT_POINTS;
            part.begun = true;
            self.blocking_changed(at, blocked);
            self.sight(at, true);
            begun += 1;
        }
        assert!(begun < CHAIN_MAX, "a bounded chain");
        assert!(self.units[crate::map::index(site)].foundation, "the site is still a site");
        begun
    }

    /// The parts after site `site` as it is finished: `SetConstructionFinished_005eff65`'s walk
    /// (each unfinished part's footprint sight up, finished, its disk down, gained by its
    /// owner). The walk asks no part whether it lives: a piece destroyed while the site was built
    /// is gained too, and pushes off whoever stands on its ground. A deleted one names none after
    /// it ([`World::deleted_unlinks`]), so it's the last. Their full hit points are the builder's
    /// to give, and only while it holds its goal ([`World::heal_parts`], asked by `finish_site`).
    /// Returns the parts finished now.
    pub(crate) fn finish_parts(&mut self, site: u32) -> u32 {
        let mut at = site;
        let mut finished = 0u32;
        for _ in 0..CHAIN_MAX {
            let Some(next) = self.chain_next(at) else { break };
            at = next;
            let part = self.units[crate::map::index(at)];
            if !part.foundation {
                continue;
            }
            // Its owner's whole `OnUnitGained` (00555ce7), its towns too: each piece joins the
            // airport's town in turn and may stretch its hull (`crate::construction_finished`).
            self.gain_part(at);
            finished += 1;
        }
        assert!(finished < CHAIN_MAX, "a bounded chain");
        assert!(!self.units[crate::map::index(site)].foundation, "the site was finished first");
        finished
    }

    /// `BuildingRepaired`'s (0060bd19) last step for the head `site` of a chain at full health:
    /// every unit after it takes its class's hit points for its owner (`SetHitPoints_00616f30`),
    /// whether the site was built or repaired, and whether the part lives: neither the loop
    /// (0060be50) nor the setter asks, so the body of a piece shot on the site has them too.
    /// Returns the parts that were short of them.
    pub(crate) fn heal_parts(&mut self, site: u32) -> u32 {
        let (mut at, mut healed) = (site, 0u32);
        for _ in 0..CHAIN_MAX {
            let Some(next) = self.chain_next(at) else { break };
            at = next;
            let part = self.units[crate::map::index(at)];
            let full = self.kind(part.owner, part.class).hit_points.max(1);
            healed += u32::from(part.hit_points != full);
            self.unit_mut(at).set_health(i64::from(full));
        }
        assert!(healed < CHAIN_MAX, "a bounded chain");
        assert!(self.chain_next(at).is_none(), "the whole chain");
        healed
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::behavior::airports::layout;
    use crate::world::tests::Fixture;

    /// The pieces' tiles step one footprint at a time along each layout, and a step below the
    /// grid's first row or column is none.
    #[test]
    fn pieces_step_along_the_layout() {
        assert_eq!(piece_tile(layout::NORTH, (8, 12), 2, 1), Some((8, 14)));
        assert_eq!(piece_tile(layout::NORTH, (8, 12), 2, 3), Some((8, 18)));
        assert_eq!(piece_tile(layout::SOUTH, (8, 12), 2, 2), Some((8, 8)));
        assert_eq!(piece_tile(layout::EAST, (8, 12), 2, 3), Some((14, 12)));
        assert_eq!(piece_tile(layout::WEST, (8, 12), 2, 1), Some((6, 12)));
        assert_eq!(piece_tile(layout::WEST, (3, 12), 2, 2), None, "below column 0");
    }

    /// A fixture with an Airport and the runway class, both two tiles square buildings, on
    /// flat ground.
    fn with_runway(fixture: &mut Fixture) {
        while fixture.classes.len() <= usize::from(RUNWAY_PIECE) {
            fixture.classes.push(crate::classes::Class::default());
        }
        for (class, hit_points) in [(AIRPORT, 100), (RUNWAY_PIECE, 990)] {
            let kind = &mut fixture.classes[usize::from(class)];
            *kind = crate::classes::Class { present: true, hit_points, ..Default::default() };
            kind.tile_size = 2;
            kind.unit_class = 2;
            kind.line_of_sight = 3.0;
        }
    }

    /// An Airport made in play on tile (8, 12) of a 24-tile map runs +x: its three pieces stand
    /// on tiles (10, 12), (12, 12) and (14, 12) with the next three serials, full health, each
    /// chained after the one before with the airport at the head, and each adds its hit points
    /// and tile to the original's checksum. The next unit made takes the serial after them.
    #[test]
    fn an_airport_made_in_play_lays_three_chained_pieces() {
        let mut fixture = Fixture::sized(12);
        with_runway(&mut fixture);
        let mut world = fixture.world(3);
        let counters = crate::parity::OriginalCounters::default();
        let before = world.original_checksum(counters);
        let airport = world.spawn(1, AIRPORT, 9.0, 13.0, None).unwrap();
        let mut at = world.index_of(airport).unwrap();
        let mut terms = crate::parity::unit_term(100, (8, 12));
        for (piece, tile) in [(1u32, (10, 12)), (2, (12, 12)), (3, (14, 12))] {
            let next = world.chain_next(at).expect("a piece follows");
            let unit = world.units()[crate::map::index(next)];
            assert_eq!(unit.id, airport + piece, "the next serial");
            assert_eq!(unit.class, RUNWAY_PIECE);
            assert_eq!(crate::original::tile_of(&world, &unit, true), tile);
            assert_eq!(unit.hit_points, 990, "made finished at full health");
            assert!(!unit.foundation, "finished as the airport is");
            assert_eq!(world.chain_container(next), Some(at), "after the unit before it");
            terms = terms.wrapping_add(crate::parity::unit_term(990, tile));
            at = next;
        }
        assert_eq!(world.chain_next(at), None, "three pieces");
        assert_eq!(world.chain_head(at), world.index_of(airport).unwrap(), "the airport heads it");
        // A file keeps the airport's layout for it and for each piece (`+0x26c`).
        for piece in 0..=RUNWAY_PIECES {
            let unit = world.unit(airport + piece).unwrap();
            assert_eq!(world.saved_runway(unit), u32::from(layout::EAST), "toward +x");
            let saved = world.fresh_entry(unit).complex.expect("a building's");
            assert_eq!(saved.runway, u32::from(layout::EAST), "in its record");
        }
        assert_eq!(world.original_checksum(counters), before.wrapping_add(terms));
        assert_eq!(world.spawn(1, 1, 12.5, 16.5, None), Ok(airport + 4), "after the pieces");
    }

    /// A building that trains an Airport, which an order out of its panel can ask of it: the
    /// Airport comes out beside it as any unit does, and its three pieces follow it in the
    /// table, chained after it (`UpdateProduction_00624df8` makes the unit as the class makes
    /// one, `EEUCAirport`'s with its pieces).
    #[test]
    fn a_trained_airport_lays_its_pieces_too() {
        let mut fixture = Fixture::sized(24);
        with_runway(&mut fixture);
        // Made to come out on foot, as a citizen would, on the Airport's two tiles.
        fixture.classes[usize::from(AIRPORT)] =
            crate::classes::Class { tile_size: 2, ..fixture.classes[2] };
        let mut world = fixture.world(3);
        let hall = world.spawn(1, 4, 15.5, 15.5, None).unwrap();
        let before = world.units().len();
        assert!(world.place_beside(world.index_of(hall).unwrap(), AIRPORT), "it comes out");
        let made = world.units()[before..].to_vec();
        assert_eq!(made[0].class, AIRPORT, "first the Airport");
        assert_eq!(made.len(), 4, "then three pieces");
        for (piece, unit) in made.iter().enumerate().skip(1) {
            assert_eq!(unit.class, RUNWAY_PIECE);
            assert_eq!(unit.id, made[0].id + u32::try_from(piece).unwrap(), "the next serial");
        }
    }

    /// An Airport given to another player (a trigger's change of owner, `ChangeUnitOwner_00638670`)
    /// keeps its id outside a tick (`crate::rebuilt`), but its old pieces fall with no body and three new pieces stand
    /// on the same tiles for the new owner, chained after it. The new owner's serials go to the
    /// airport's replacement first, then to the pieces in order; the airport's and each piece's
    /// bob draw is spent, so the generator moves on by four.
    #[test]
    fn an_airport_changing_hands_lays_new_pieces_for_its_new_owner() {
        let (mut fixture, mut other) = (Fixture::sized(12), Fixture::sized(12));
        for fixture in [&mut fixture, &mut other] {
            fixture.players = 3;
            with_runway(fixture);
        }
        let mut twin = other.world(3);
        let mut world = fixture.world(3);
        let mut airport = 0;
        let mut first = 0;
        for world in [&mut world, &mut twin] {
            airport = world.spawn(1, AIRPORT, 9.0, 13.0, None).unwrap();
            first = world.spawn(2, 1, 13.5, 9.5, None).unwrap();
        }
        let index = world.index_of(airport).unwrap();
        let old: [u32; 3] = [airport + 1, airport + 2, airport + 3];
        world.set_owner(index, 2);
        for id in old {
            let piece = world.units().iter().find(|u| u.id == id).copied().unwrap();
            assert!(!piece.alive && piece.corpse == 0, "an old piece falls with no body");
        }
        let mut at = index;
        for (piece, tile) in [(2u32, (10, 12)), (3, (12, 12)), (4, (14, 12))] {
            let next = world.chain_next(at).expect("a new piece follows");
            let unit = world.units()[crate::map::index(next)];
            assert_eq!(unit.id, first + piece, "the new owner's serials, after the replacement");
            assert_eq!((unit.owner, unit.class), (2, RUNWAY_PIECE));
            assert!(unit.alive && !unit.foundation, "finished, as the airport is");
            assert_eq!(crate::original::tile_of(&world, &unit, true), tile);
            at = next;
        }
        assert_eq!(world.chain_next(at), None, "three new pieces");
        let kept = world.units()[crate::map::index(index)].id;
        assert_eq!(kept, airport, "outside a tick the port keeps its id (`crate::rebuilt`)");
        for _ in 0..4 {
            let _ = twin.random_fraction();
        }
        assert_eq!(world.random_fraction(), twin.random_fraction(), "four bob draws spent");
    }

    /// An Airport that changes hands leaves its old owner's town before its runway pieces do
    /// (`RemoveBuildingFromTowns_00559eca`, called for the Airport, then for each piece in chain
    /// order; probed in NeoEE's own code on the campaign's Cavalry of the Sky), whether a trigger
    /// gives it away in place or a priest converts it, which makes a unit of its own. On a town of
    /// the four alone, in a row, the hull shrinks from the Airport's end: the next piece becomes
    /// its corner and gets a point, with its draws, and then the piece after that. An airplane
    /// inside goes with it and one flying stays its owner's, and neither lays a point.
    #[test]
    fn an_airport_changing_hands_leaves_its_town_before_its_pieces() {
        for (converted, planes) in [(false, false), (false, true), (true, false), (true, true)] {
            let mut fixture = Fixture::sized(12);
            fixture.players = 3;
            with_runway(&mut fixture);
            fixture.classes[usize::from(AIRPORT)].transport_capacity = 4;
            let mut plane = fixture.classes[1];
            (plane.unit_class, plane.can_fly, plane.population) = (3, true, 1);
            plane.flight.height = 1.0;
            fixture.classes[1] = plane;
            let point = usize::from(crate::start::PATH_POINT);
            let count = fixture.classes.len().max(point + 1);
            fixture.classes.resize(count, crate::classes::Class::default());
            (fixture.classes[point].present, fixture.classes[point].hit_points) = (true, 1);
            let mut world = fixture.world(3);
            world.start_towns();
            let airport = world.spawn(1, AIRPORT, 9.0, 13.0, None).unwrap();
            world.gain_finished(airport);
            let index = world.index_of(airport).unwrap();
            let flown = planes.then(|| {
                let [inside, outside] =
                    [7.5, 13.5].map(|x| world.spawn(1, 1, x, 9.5, None).unwrap());
                let at = world.index_of(inside).unwrap();
                world.board(at, index);
                assert_eq!(world.occupants(airport).1, 1, "one inside");
                (at, outside)
            });
            let tiles = |world: &World<'_>, owner: u8| -> std::vec::Vec<(u16, u16)> {
                let points = world.town_points().iter().filter(|p| p.owner == owner);
                let mut tiles: std::vec::Vec<_> = points.map(|p| p.tile).collect();
                tiles.sort_unstable();
                tiles
            };
            let before = tiles(&world, 1);
            assert_eq!(before.len(), 2, "a point at each end: {before:?}");
            let mut twin = rts_engine::random::Random::with_state(world.random_state());
            world.added.ticking = true;
            let base = if converted {
                world.convert(index, 2).expect("room for it")
            } else {
                world.set_owner(index, 2);
                world.units()[crate::map::index(index)].id
            };
            let mut draws = 0u32;
            while twin.state() != world.random_state() {
                let _ = twin.generate();
                draws += 1;
                assert!(draws < 64, "the same generator");
            }
            world.add_pending_units();
            world.added.ticking = false;
            world.apply_unit_swaps();
            assert!(world.town_list(1).towns().is_empty(), "the old owner's town is gone");
            assert!(tiles(&world, 1).is_empty(), "and its points");
            assert_eq!(tiles(&world, 2), before, "the new owner's town has the same");
            if let Some((inside, outside)) = flown {
                let inside = world.units()[crate::map::index(inside)];
                assert_eq!((inside.owner, inside.held), (2, true), "inside, its new owner's");
                assert_eq!(world.occupants(base).1, 1, "in the new airport");
                assert_eq!(world.unit(outside).unwrap().owner, 1, "the one flying is not");
            }
            // Four bob draws, then three for each point laid: the new owner's one with the
            // airport and one with each piece as his hull grows, and the two the old hull got as
            // it shrank (its pieces leaving first, from the middle and the far end, lay none). An
            // airplane inside is made anew with three of its own, the same down either road.
            let own = if planes { 3 } else { 0 };
            assert_eq!(draws, 4 + 3 * 4 + 3 * 2 + own, "two points on the shrinking hull");
        }
    }

    /// An Airport laid as a foundation lays its pieces as foundations at one hit point. As the
    /// site begins its pieces take 2 hit points and their footprints' sight; finished, they lay
    /// their disks down and take their full health.
    #[test]
    fn a_foundation_s_pieces_follow_its_construction() {
        let mut fixture = Fixture::sized(12);
        with_runway(&mut fixture);
        let mut world = fixture.world(3);
        let site = world.spawn_foundation(1, AIRPORT, (9.0, 13.0)).unwrap();
        let site = world.index_of(site).unwrap();
        let first = world.chain_next(site).expect("a piece");
        let piece = world.units()[crate::map::index(first)];
        assert!(piece.foundation && !piece.begun, "laid waiting");
        assert!(piece.unpaid && !world.units()[crate::map::index(site)].unpaid, "the site's paid");
        assert_eq!(piece.hit_points, 1, "one hit point");
        assert_eq!(world.map().visibility(1, 10, 12), 0, "a waiting piece sees nothing");
        world.unit_mut(site).hit_points = 2;
        assert!(world.begin_site(site), "the site begins");
        let piece = world.units()[crate::map::index(first)];
        assert!(piece.begun && piece.hit_points == 2, "begun at two");
        // A counter of 2 is a tile explored (1) and seen once.
        assert_eq!(world.map().visibility(1, 10, 12), 2, "its footprint seen");
        assert_eq!(world.map().visibility(1, 17, 13), 0, "no disk yet");
        world.unit_mut(site).hit_points = 100;
        assert!(world.finish_construction(site, 1), "finished");
        let piece = world.units()[crate::map::index(first)];
        assert!(!piece.foundation && !piece.unpaid, "finished with the site, and paid");
        assert_eq!(piece.hit_points, 2, "its builder heals it, not the finish");
        assert_eq!(world.map().visibility(1, 17, 13), 2, "the last piece's disk seen");
        assert_eq!(world.heal_parts(site), RUNWAY_PIECES, "all three were short");
        assert_eq!(world.units()[crate::map::index(first)].hit_points, 990, "full health");
    }

    /// An Airport's second piece deleted before a builder comes, the third dying with it: as the
    /// site begins both take 2 hit points and their footprints are seen, bodies that they are
    /// (0060d980 asks no part whether it lives), and the footprints go with the bodies. In NeoEE's
    /// mixed game 5053, tick 9,024, the two dead pieces had 2 hit points, and the port's none.
    #[test]
    fn a_piece_dead_before_its_airport_is_begun_begins_with_it() {
        let mut fixture = Fixture::sized(12);
        with_runway(&mut fixture);
        let mut world = fixture.world(3);
        let airport = world.spawn_foundation(1, AIRPORT, (9.0, 13.0)).unwrap();
        let site = world.index_of(airport).unwrap();
        let pieces = [1, 2, 3].map(|piece| world.index_of(airport + piece).unwrap());
        world.unit_mut(pieces[1]).hit_points = 0;
        world.kill_as(pieces[1], crate::units::Killed::Dying);
        let at = |world: &World<'_>, piece: u32| world.units()[crate::map::index(piece)];
        for piece in &pieces[1..] {
            let body = at(&world, *piece);
            assert!(!body.alive && !body.deleted && body.hit_points == 0, "a body");
            assert_eq!(world.map().visibility(1, body.tile().0, body.tile().1), 0, "it waits");
        }
        world.unit_mut(site).hit_points = 2;
        assert!(world.begin_site(site), "the site begins");
        for piece in pieces {
            let part = at(&world, piece);
            assert!(part.begun && part.hit_points == 2, "begun at two");
            assert_eq!(part.alive, piece == pieces[0], "nobody comes back");
            assert_eq!(world.map().visibility(1, part.tile().0, part.tile().1), 2, "seen");
        }
        // The builder of a finished site heals every part, the bodies too (0060be50).
        assert_eq!(world.heal_parts(site), RUNWAY_PIECES, "all three were short");
        for piece in pieces {
            let part = at(&world, piece);
            assert_eq!((part.hit_points, part.alive), (990, piece == pieces[0]), "a body is one");
        }
        for piece in &pieces[1..] {
            world.unit_mut(*piece).corpse = 0;
        }
        world.delete_queued();
        for piece in &pieces[1..] {
            let gone = at(&world, *piece);
            assert!(gone.deleted, "its body went");
            assert_eq!(world.map().visibility(1, gone.tile().0, gone.tile().1), 1, "unseen");
        }
    }

    /// Each piece of a finished Airport joins its towns in its turn (005eff65's walk calls
    /// `OnUnitGained` 00555ce7 for every part): on a row, the first makes the group's two
    /// points, and each after it moves the hull's end one piece on, which drops the end's point
    /// and makes another. Four points are made and two left, the last with the last serial.
    /// NeoEE makes three so in the emulator's game 40001 at tick 6617, in a town that stands.
    #[test]
    fn a_finished_airport_s_pieces_join_its_town_one_by_one() {
        let mut fixture = Fixture::sized(12);
        with_runway(&mut fixture);
        let point = usize::from(crate::start::PATH_POINT);
        if fixture.classes.len() <= point {
            fixture.classes.resize(point + 1, crate::classes::Class::default());
        }
        fixture.classes[point].present = true;
        fixture.classes[point].hit_points = 1;
        let mut world = fixture.world(3);
        world.start_towns();
        let airport = world.spawn_foundation(1, AIRPORT, (9.0, 13.0)).unwrap();
        let site = world.index_of(airport).unwrap();
        world.unit_mut(site).hit_points = 2;
        assert!(world.begin_site(site), "the site begins");
        assert!(world.town_points().is_empty(), "a site is in no town");
        world.unit_mut(site).hit_points = 100;
        assert!(world.finish_construction(site, 1), "finished");
        assert_eq!(world.town_list(1).towns().len(), 1, "one town");
        assert_eq!(world.town_list(1).towns()[0].tiles, 4, "the airport and its pieces");
        let points: std::vec::Vec<_> =
            world.town_points().iter().map(|p| (p.tile, p.id - airport)).collect();
        assert_eq!(points.len(), 2, "the row's two ends: {points:?}");
        assert_eq!((points[0].0, points[1].0), ((8, 12), (14, 12)));
        // The pieces took the three serials after the airport's, the points four more.
        assert_eq!(points[1].1, 7, "the fourth point made");
    }

    /// An airport's pieces deleted while it is still a site, the second (and the third with it)
    /// and then the first: as it is finished, the first is gained all the same (005eff65 asks no
    /// part whether it lives), so the town takes its tile and a unit standing on its ground is
    /// moved off; the second, which the first no longer names, is not. In NeoEE's mixed game
    /// 5066, tick 11,693, the town made a patrol point on such a piece's tile, and the port none.
    #[test]
    fn a_piece_deleted_while_its_airport_is_built_is_gained_with_it() {
        let mut fixture = Fixture::sized(12);
        with_runway(&mut fixture);
        let point = usize::from(crate::start::PATH_POINT);
        if fixture.classes.len() <= point {
            fixture.classes.resize(point + 1, crate::classes::Class::default());
        }
        fixture.classes[point].present = true;
        fixture.classes[point].hit_points = 1;
        let mut world = fixture.world(3);
        world.start_towns();
        let airport = world.spawn_foundation(1, AIRPORT, (9.0, 13.0)).unwrap();
        let site = world.index_of(airport).unwrap();
        world.unit_mut(site).hit_points = 2;
        assert!(world.begin_site(site), "the site begins");
        for piece in [2, 1] {
            let at = world.index_of(airport + piece).unwrap();
            world.remove_as(at, crate::units::Killed::Gone);
            world.delete_queued();
            assert!(world.units()[crate::map::index(at)].deleted, "piece {piece} is gone");
        }
        let walker = world.spawn(1, 1, 10.5, 12.5, None).unwrap();
        world.unit_mut(site).hit_points = 100;
        assert!(world.finish_construction(site, 1), "finished");
        assert_eq!(world.town_list(1).towns()[0].tiles, 2, "the airport and its first piece");
        let mut points: std::vec::Vec<_> = world.town_points().iter().map(|p| p.tile).collect();
        points.sort_unstable();
        assert_eq!(points, [(8, 12), (10, 12)], "a point on each, in whichever order");
        let walker = world.units()[crate::map::index(world.index_of(walker).unwrap())];
        let on = |at: (u32, u32)| (10..12).contains(&at.0) && (12..14).contains(&at.1);
        assert!(!on(walker.tile()), "moved off the piece's ground: {:?}", walker.tile());
    }

    /// A finished Airport with hurt pieces, its head repaired to full health: the repair goal's
    /// condition brings every piece to its class's hit points (`BuildingRepaired` 0060bd19); a
    /// head short of full health leaves them as they are.
    #[test]
    fn a_repaired_airport_s_pieces_are_brought_to_full_health() {
        let mut fixture = Fixture::sized(12);
        with_runway(&mut fixture);
        let mut world = fixture.world(5);
        let citizen = world.spawn(1, 2, 12.5, 8.5, None).unwrap();
        let airport = world.spawn(1, AIRPORT, 9.0, 13.0, None).unwrap();
        let (citizen, head) = (world.index_of(citizen).unwrap(), world.index_of(airport).unwrap());
        let piece = world.chain_next(head).expect("a piece");
        let full = world.units()[crate::map::index(piece)].hit_points;
        world.unit_mut(piece).hit_points = full / 2;
        let whole = world.units()[crate::map::index(head)].hit_points;
        world.unit_mut(head).hit_points = whole - 1;
        assert!(!world.finish_site(citizen, airport), "short of full health");
        assert_eq!(world.units()[crate::map::index(piece)].hit_points, full / 2, "as it was");
        world.unit_mut(head).hit_points = whole;
        assert!(world.finish_site(citizen, airport), "repaired");
        assert_eq!(world.units()[crate::map::index(piece)].hit_points, full, "and its piece");
    }

    /// A piece its owner deleted, given hit points since by the site's builders, loses them when
    /// the airport dies: `EEComplexUnit::Kill` (005ed43f) asks only for hit points. In NeoEE's
    /// battle 150022 two pieces dead since tick 162 stood at 2 hit points until their site was
    /// deleted at 357, and at 0 after it; the port left them their 2.
    #[test]
    fn a_dead_piece_with_hit_points_dies_with_its_airport() {
        let mut fixture = Fixture::sized(12);
        with_runway(&mut fixture);
        let mut world = fixture.world(3);
        let airport = world.spawn(1, AIRPORT, 9.0, 13.0, None).unwrap();
        world.step();
        let head = world.index_of(airport).unwrap();
        let pieces = [1, 2, 3].map(|piece| world.index_of(airport + piece).unwrap());
        world.remove_as(pieces[1], crate::units::Killed::Dying);
        for piece in &pieces[1..] {
            assert!(!world.units()[*piece as usize].alive, "the second and the third fell");
            world.unit_mut(*piece).hit_points = 2;
        }
        world.remove_as(head, crate::units::Killed::Dying);
        for piece in pieces {
            let unit = world.units()[piece as usize];
            assert_eq!((unit.alive, unit.hit_points), (false, 0), "nothing left");
            assert_eq!(unit.action, crate::death::DYING, "its body dying");
        }
    }

    /// A piece deleted before its airport's site was begun gets 2 hit points from the first
    /// builder, so once the airport is finished it sees its disk as the living pieces do: the
    /// sight asks for hit points alone (005ea2aa, 005ef17b). Killed again with the airport it
    /// takes the disk up. In NeoEE's game air 9014, tick 7,565, such a piece saw 25 tiles the
    /// port left dark, and two helicopters fought on against it at 14,747. The attack's test
    /// (0060b5cb, 0x7d3) finds it standing too, until it dies again. Deleted, it is part of no
    /// chain, so it keeps its owner in the game from the finish to that second death
    /// (00555ce7, 0055c397): in the same game NeoEE ended at 34,237, where the port still
    /// counted a piece whose airport was gone.
    #[test]
    fn a_dead_piece_with_hit_points_sees_and_can_be_shot() {
        const ENEMY_UNIT_DESTROYED: u16 = 2003;
        let mut fixture = Fixture::sized(12);
        with_runway(&mut fixture);
        fixture.players = 3;
        fixture.classes[usize::from(RUNWAY_PIECE)].keeps_player_alive = true;
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        let airport = world.spawn_foundation(1, AIRPORT, (9.0, 13.0)).unwrap();
        let site = world.index_of(airport).unwrap();
        let last = world.index_of(airport + 3).unwrap();
        world.remove_as(last, crate::units::Killed::Gone);
        world.delete_queued();
        assert!(world.units()[crate::map::index(last)].deleted, "deleted before it is begun");
        world.unit_mut(site).hit_points = 2;
        assert!(world.begin_site(site), "the site begins");
        let seen = |world: &World<'_>| world.map().visibility(1, 17, 13) & 0xff;
        assert!(seen(&world) < 2, "past the footprint of a site");
        world.unit_mut(site).hit_points = 100;
        assert!(world.finish_construction(site, 1), "finished");
        let piece = world.units()[crate::map::index(last)];
        assert!(!piece.alive && piece.hit_points > 0 && piece.standing(), "dead, and standing");
        assert_eq!(world.sight_mode(&piece), Some(crate::sight::Sight::Disk));
        assert_eq!(seen(&world), 2, "seen by the last piece's disk alone");
        assert_eq!(world.keepers()[1], 1, "the one piece no chain holds keeps its owner in");
        let attacker = world.spawn(2, 1, 17.5, 16.5, None).unwrap();
        let attacker = world.index_of(attacker).unwrap();
        let target = crate::behavior::Target::Unit { id: airport + 3, tile: (14, 12) };
        world.unit_mut(attacker).goal = crate::behavior::Goal { target, player: true, attempts: 0 };
        assert!(!world.condition(attacker, ENEMY_UNIT_DESTROYED), "it goes on");
        world.remove_as(site, crate::units::Killed::Dying);
        assert_eq!(world.units()[crate::map::index(last)].hit_points, 0, "dead again");
        assert_eq!(seen(&world), 1, "its disk taken up, and the tile explored");
        assert_eq!(world.keepers()[1], 0, "and nothing keeps its owner in");
        assert!(world.condition(attacker, ENEMY_UNIT_DESTROYED), "and now it stops");
    }

    /// A player whose last things are the pieces of a dead Airport is beaten on the tick the
    /// Airport dies, one of them deleted before builders raised it or not: `OnUnitKilled`
    /// (0055c397) takes that one off the count as it dies again. NeoEE ended its game air 9014
    /// so at tick 34,237, and the port played on.
    #[test]
    fn the_pieces_of_a_dead_airport_keep_nobody_in() {
        for deleted in [false, true] {
            let mut fixture = Fixture::sized(12);
            with_runway(&mut fixture);
            fixture.players = 3;
            for class in [1, AIRPORT, RUNWAY_PIECE] {
                fixture.classes[usize::from(class)].keeps_player_alive = true;
            }
            let mut world = fixture.world(3);
            world.set_conquest(true);
            world.set_war(1, 2, true);
            world.spawn(2, 1, 17.5, 16.5, None).unwrap();
            let airport = world.spawn_foundation(1, AIRPORT, (9.0, 13.0)).unwrap();
            let site = world.index_of(airport).unwrap();
            if deleted {
                let last = world.index_of(airport + 3).unwrap();
                world.remove_as(last, crate::units::Killed::Gone);
                world.delete_queued();
            }
            world.unit_mut(site).hit_points = 2;
            assert!(world.begin_site(site), "the site begins");
            world.unit_mut(site).hit_points = 100;
            assert!(world.finish_construction(site, 1), "finished");
            let keepers = 1 + i32::from(deleted);
            assert_eq!(world.keepers()[1], keepers, "the airport, and a loose piece");
            world.step();
            assert!(!world.over(), "both sides stand");
            world.remove_as(site, crate::units::Killed::Dying);
            assert_eq!(world.keepers()[1], 0, "nothing is left, the bodies lying there");
            world.step();
            assert!(world.over() && world.result_of(1) == 2, "beaten at that tick's judgement");
            assert_eq!(world.result_of(2), 1, "and the other side wins");
        }
    }

    /// An Airport that changes hands takes itself and a dead piece builders raised off its old
    /// owner's count: the old airport's Kill goes down its chain (005ed61d), whatever lives
    /// there. Its linked pieces, never counted, take nothing off (0055c397 asks `+0x1cc`).
    #[test]
    fn an_airport_changing_hands_leaves_its_old_owner_no_keeper() {
        let mut fixture = Fixture::sized(12);
        with_runway(&mut fixture);
        fixture.players = 3;
        for class in [AIRPORT, RUNWAY_PIECE] {
            fixture.classes[usize::from(class)].keeps_player_alive = true;
        }
        let mut world = fixture.world(3);
        let airport = world.spawn_foundation(1, AIRPORT, (9.0, 13.0)).unwrap();
        let site = world.index_of(airport).unwrap();
        let last = world.index_of(airport + 3).unwrap();
        world.remove_as(last, crate::units::Killed::Gone);
        world.delete_queued();
        world.unit_mut(site).hit_points = 2;
        assert!(world.begin_site(site), "the site begins");
        world.unit_mut(site).hit_points = 100;
        assert!(world.finish_construction(site, 1), "finished");
        world.step();
        assert_eq!(world.keepers()[1], 2, "the airport and the loose piece");
        world.set_owner(site, 2);
        world.step();
        assert_eq!(world.units()[crate::map::index(last)].hit_points, 0, "dead again");
        assert_eq!((world.keepers()[1], world.keepers()[2]), (0, 1), "the new owner's alone");
    }

    /// An Airport that dies as a site, while its builders are raising a piece deleted before,
    /// moves no count: the piece was never gained (00555ce7), and `OnUnitKilled` (0055c397)
    /// asks of a building that it is finished. So a soldier alone keeps the player in, and its
    /// death beats the player.
    #[test]
    fn an_airport_that_dies_as_a_site_moves_no_keeper() {
        let mut fixture = Fixture::sized(12);
        with_runway(&mut fixture);
        fixture.players = 3;
        for class in [1, AIRPORT, RUNWAY_PIECE] {
            fixture.classes[usize::from(class)].keeps_player_alive = true;
        }
        let mut world = fixture.world(3);
        world.set_conquest(true);
        world.set_war(1, 2, true);
        world.spawn(2, 1, 17.5, 16.5, None).unwrap();
        let soldier = world.spawn(1, 1, 12.5, 8.5, None).unwrap();
        let airport = world.spawn_foundation(1, AIRPORT, (9.0, 13.0)).unwrap();
        let site = world.index_of(airport).unwrap();
        let last = world.index_of(airport + 3).unwrap();
        world.remove_as(last, crate::units::Killed::Gone);
        world.delete_queued();
        world.unit_mut(site).hit_points = 2;
        assert!(world.begin_site(site), "the site begins");
        assert_eq!(world.units()[crate::map::index(last)].hit_points, 2, "the piece is raised");
        world.step();
        assert_eq!(world.keepers()[1], 1, "the soldier alone");
        world.remove_as(site, crate::units::Killed::Dying);
        assert_eq!(world.units()[crate::map::index(last)].hit_points, 0, "the piece dies with it");
        assert_eq!(world.keepers()[1], 1, "the soldier still");
        world.step();
        assert!(!world.over(), "so the player is in");
        let soldier = world.index_of(soldier).unwrap();
        world.remove_as(soldier, crate::units::Killed::Dying);
        world.step();
        assert_eq!((world.keepers()[1], world.result_of(1)), (0, 2), "and beaten without it");
    }

    /// `Kill` (005ed43f) does nothing to a part at exactly 0 hit points, and so doesn't reach
    /// those after it (005ed46b, 005ed61d): an Airport killed takes its first piece and leaves
    /// the second, which stands with none, and the third. One below 0 dies with the rest. A
    /// stranded Airport at 0 is deleted alone, for the queue takes it though the kill does not.
    #[test]
    fn a_kill_stops_at_a_part_with_no_hit_points() {
        for (health, stranded) in [(0i64, false), (-3, false), (0, true)] {
            let mut fixture = Fixture::sized(12);
            with_runway(&mut fixture);
            let mut world = fixture.world(3);
            let airport = world.spawn(1, AIRPORT, 9.0, 13.0, None).unwrap();
            world.step();
            let part = |world: &World<'_>, at: u32| *world.unit(airport + at).unwrap();
            let second = world.index_of(airport + 2).unwrap();
            let head = world.index_of(airport).unwrap();
            if stranded {
                world.unit_mut(head).set_health(0);
                assert!(world.strand(airport), "it goes");
                assert!(!part(&world, 0).alive, "queued for delete");
                assert!((1..=3).all(|at| part(&world, at).alive), "its pieces stand");
                world.step();
                assert!(part(&world, 0).deleted && part(&world, 1).alive, "alone");
                continue;
            }
            world.unit_mut(second).set_health(health);
            world.remove(head);
            assert!(!part(&world, 0).alive && !part(&world, 1).alive, "the head and the first");
            assert_eq!(part(&world, 2).alive, health == 0, "at {health}");
            assert_eq!(part(&world, 3).alive, health == 0, "and what follows it");
            world.step();
        }
    }

    /// An airport whose second piece its owner deleted, the third going with it: once both are
    /// deleted, the chain ends at the second (005e91c3), so a builder whose nearest piece was
    /// the third is sent to the second, though it's gone too, and an attack may name the second
    /// alone. In NeoEE's mixed game 5079, tick 1,216, a citizen sent to repair such an airport
    /// walked to its second piece's tile, and the port's to the third's.
    #[test]
    fn a_chain_ends_at_its_first_deleted_piece() {
        let mut fixture = Fixture::sized(12);
        with_runway(&mut fixture);
        let mut world = fixture.world(3);
        let airport = world.spawn(1, AIRPORT, 9.0, 13.0, None).unwrap();
        world.step();
        let head = world.index_of(airport).unwrap();
        let pieces = [1, 2, 3].map(|piece| world.index_of(airport + piece).unwrap());
        let nearest = |world: &World<'_>| world.pick_gate_part_from((15.0, 16.0), head);
        assert_eq!(nearest(&world), Some(pieces[2]), "the third stands nearest");
        world.remove_as(pieces[1], crate::units::Killed::Gone);
        assert_eq!(nearest(&world), Some(pieces[2]), "linked until it is deleted");
        world.delete_queued();
        assert!(pieces[1..].iter().all(|p| world.units()[*p as usize].deleted), "both gone");
        assert_eq!(world.chain_next(pieces[0]), Some(pieces[1]), "the first names it still");
        assert_eq!(world.chain_next(pieces[1]), None, "and it names nothing");
        assert_eq!(nearest(&world), Some(pieces[1]), "so the second is picked");
        assert!(world.stands_or_was_part(pieces[1]), "an attack may name it");
        assert!(!world.stands_or_was_part(pieces[2]), "and not the third");
        // An attack on the airport is aimed at the deleted second, an order's, a unit's goal and
        // a projectile's alike. The port stopped here in mixed game 5053 on night46: its checks
        // walked up from the piece, which names none before it.
        let attacker = world.spawn(1, 1, 15.0, 16.0, None).unwrap();
        let (second, standing) = (airport + 2, *world.unit(airport).unwrap());
        assert_eq!(world.attacked_part(attacker, &standing), second, "an order's");
        let target = crate::behavior::Target::Unit { id: airport, tile: (8, 12) };
        let goal = crate::behavior::Goal { target, player: true, attempts: 0 };
        let aimed = world.attack_goal_aimed(world.index_of(attacker).unwrap(), goal);
        let named = |goal: crate::behavior::Goal| match goal.target {
            crate::behavior::Target::Unit { id, .. } => Some(id),
            _ => None,
        };
        assert_eq!(named(aimed), Some(second), "a unit's goal");
        assert_eq!(world.projectile_goal_target(airport, (15.0, 16.0)), second, "a projectile's");
        assert!(!world.chain_holds(head, pieces[2]), "the third is no part any more");
    }

    /// The edge of the grid: a step that lands exactly on row or column 0 is a tile, one
    /// past it is none (`checked_sub`), and the pieces of the north and east layouts never
    /// fail on the low side.
    #[test]
    fn a_piece_may_land_on_the_first_row_or_column() {
        assert_eq!(piece_tile(layout::WEST, (6, 3), 2, 3), Some((0, 3)), "exactly column 0");
        assert_eq!(piece_tile(layout::SOUTH, (3, 4), 2, 2), Some((3, 0)), "exactly row 0");
        assert_eq!(piece_tile(layout::SOUTH, (3, 3), 2, 2), None, "one row short");
        assert_eq!(piece_tile(layout::NORTH, (0, 0), 1, 1), Some((0, 1)));
        assert_eq!(piece_tile(layout::EAST, (0, 0), 1, 1), Some((1, 0)));
    }

    /// An airport made near the east edge of a 24-tile map runs its runway toward the map's
    /// centre, -x (`runway_layout` 00600e64): its pieces stand on the tiles 2, 4 and 6 to its
    /// west; one near the north edge runs -y.
    #[test]
    fn the_runway_runs_toward_the_maps_centre() {
        let mut fixture = Fixture::sized(12);
        with_runway(&mut fixture);
        let mut world = fixture.world(3);
        let east = world.spawn(1, AIRPORT, 21.0, 13.0, None).unwrap();
        let mut at = world.index_of(east).unwrap();
        let mut tiles = std::vec::Vec::new();
        while let Some(next) = world.chain_next(at) {
            let unit = world.units()[crate::map::index(next)];
            tiles.push(crate::original::tile_of(&world, &unit, true));
            at = next;
        }
        assert_eq!(tiles, [(18, 12), (16, 12), (14, 12)], "west, toward the centre");
        let north = world.spawn(1, AIRPORT, 13.0, 21.0, None).unwrap();
        let mut at = world.index_of(north).unwrap();
        let mut tiles = std::vec::Vec::new();
        while let Some(next) = world.chain_next(at) {
            let unit = world.units()[crate::map::index(next)];
            tiles.push(crate::original::tile_of(&world, &unit, true));
            at = next;
        }
        assert_eq!(tiles, [(12, 18), (12, 16), (12, 14)], "-y, toward the centre");
    }

    /// Only an Airport lays pieces: any other unit asked gets none and takes no serial.
    #[test]
    fn a_unit_that_is_no_airport_lays_no_pieces() {
        let mut fixture = Fixture::sized(12);
        with_runway(&mut fixture);
        let mut world = fixture.world(3);
        let unit = world.spawn(1, 1, 12.5, 16.5, None).unwrap();
        let index = world.index_of(unit).unwrap();
        assert_eq!(world.place_runway_pieces(index, false, true), 0);
        assert_eq!(world.chain_next(index), None);
        assert_eq!(world.spawn(1, 1, 14.5, 16.5, None), Ok(unit + 1), "no serial taken");
    }
}

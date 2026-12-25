//! Which units a transport takes and where it may set them down: the transport classes' slots
//! 60 (`CanTransport`) and 61 (`CanUnloadAt`) with each kind's override (`notes/movement.md`
//! 5.1). The base class (`EEUCTransport`, the helicopter's) asks only the passenger's fit flag
//! and a plain tile; the land transport and the Fortress, which derives from it, also keep to the
//! transport's own area; the ship asks that the areas be related across water and shore
//! (`FUN_00607751`), from the continent manager's areas (`crate::continents`).

use crate::continents::{CLIFF, LAND, WATER};
use crate::map::{TILE_CLASS_CLIFF, TILE_CLASS_DEEP_WATER};
use crate::transport::kind_of;
use crate::world::World;
use rts_engine::scalar::X87;

/// The kinds of `crate::transport::KINDS`, by position.
const LAND_TRANSPORT: usize = 0;
const HELICOPTER: usize = 1;
const NAVAL: usize = 2;
const FORTRESS: usize = 3;

impl World<'_> {
    /// Whether transport `host` may take unit `index` aboard (class slot 60): the passenger's
    /// class fits the transport's kind (`EEUCTransport::CanTransport` 00609095); a land
    /// transport or a Fortress also needs both on the map and in one area
    /// (`EEUCLandTransport::CanTransport` 006057cd), a ship both on the map and their areas
    /// related (`EEUCNavalTransport::CanTransport` 006075f9).
    pub(crate) fn transport_takes(&self, host: u32, index: u32) -> bool {
        let (carrier, passenger) =
            (self.units[crate::map::index(host)], self.units[crate::map::index(index)]);
        let Some(kind) = kind_of(self.kind(carrier.owner, carrier.class)) else { return false };
        let fits = self.kind(passenger.owner, passenger.class).fits[kind];
        // A unit held off the map stands at −10000 in the original, which these refuse.
        let placed = !carrier.held && !passenger.held;
        // A Fortress is a building, whose tile is its footprint's low corner (006057cd).
        let (own, theirs) =
            (self.area_at(self.anchor(&carrier)), self.area_at(self.anchor(&passenger)));
        let takes = match kind {
            LAND_TRANSPORT | FORTRESS => placed && own == theirs && fits,
            NAVAL => placed && fits && self.areas_related(own, theirs),
            _ => fits,
        };
        assert!(kind <= FORTRESS, "a known kind");
        assert!(!takes || fits, "every kind asks the fit flag");
        takes
    }

    /// Whether transport `host` may unload at tile `(x, y)` (class slot 61). The base
    /// (`EEUCTransport::CanUnloadAt` 0060a15b): a tile of the map, not a cliff, off the
    /// diamond's edge lines. The helicopter (00605099) refuses deep water too; the land
    /// transport (00605844) needs the tile in its own area; the Fortress (00601e7d) needs that
    /// and the tile's centre within its unloading reach. The ship (0060766b) refuses deep water
    /// and cliffs, needs areas at both ends and the base, and then: from a land area, the areas
    /// related; from water, the two areas touching; from any other, nothing more.
    pub(crate) fn transport_unloads_at(&self, host: u32, (x, y): (u32, u32)) -> bool {
        let carrier = self.units[crate::map::index(host)];
        let class = self.kind(carrier.owner, carrier.class);
        let Some(kind) = kind_of(class) else { return false };
        let Some(tile) = self.map.tile(x, y) else { return false };
        let base = tile.class != TILE_CLASS_CLIFF && !self.map.edge_line(x, y);
        let (own, target) = (self.area_at(self.anchor(&carrier)), self.area_at((x, y)));
        let unloads = match kind {
            HELICOPTER => tile.class != TILE_CLASS_DEEP_WATER && base,
            LAND_TRANSPORT => own == target && base,
            FORTRESS => {
                // Single-precision centre, then the squared distance in the FPU's precision.
                #[allow(clippy::cast_precision_loss, reason = "map coordinates are small")]
                let centre = (x as f32 + 0.5, y as f32 + 0.5);
                let dy = X87::load(carrier.y) - centre.1;
                let dx = X87::load(carrier.x) - centre.0;
                let reach = X87::load(class.unload_range) * class.unload_range;
                dy * dy + dx * dx <= reach && own == target && base
            }
            NAVAL => self.ship_unloads_at(tile.class, own, target, base),
            _ => base,
        };
        assert!(!unloads || base, "every kind asks the base test");
        assert!(x < self.map.side() && y < self.map.side(), "a tile of the grid");
        unloads
    }

    /// Why transport `host` does not unload at `(x, y)`, for a report: 0 off the grid or no
    /// transport kind, 1 a cliff or an edge line, 2 a helicopter over deep water, 3 another area
    /// (a land transport or a Fortress), 4 beyond a Fortress's reach, 5 a ship at deep water or a
    /// cliff, 6 a ship with an end in no area, 7 a ship whose areas do not meet; 8 when it does.
    pub fn unload_refusal(&self, host: u32, (x, y): (u32, u32)) -> u8 {
        let carrier = self.units[crate::map::index(host)];
        let class = self.kind(carrier.owner, carrier.class);
        let (Some(kind), Some(tile)) = (kind_of(class), self.map.tile(x, y)) else { return 0 };
        let (own, target) = (self.area_at(self.anchor(&carrier)), self.area_at((x, y)));
        let why = if self.transport_unloads_at(host, (x, y)) {
            8
        } else if tile.class == TILE_CLASS_CLIFF || self.map.edge_line(x, y) {
            1
        } else if kind == HELICOPTER {
            2
        } else if kind == LAND_TRANSPORT || own != target && kind == FORTRESS {
            3
        } else if kind == FORTRESS {
            4
        } else if tile.class == TILE_CLASS_DEEP_WATER {
            5
        } else if self.continents().area(own).is_none() || self.continents().area(target).is_none()
        {
            6
        } else {
            7
        };
        assert!(why <= 8, "a reason");
        assert!(x < self.map.side() || why == 0, "a tile of the grid");
        why
    }

    /// The ship's own unloading test (`EEUCNavalTransport::CanUnloadAt` 0060766b), past the tile.
    fn ship_unloads_at(&self, class: u8, own: u16, target: u16, base: bool) -> bool {
        if class == TILE_CLASS_DEEP_WATER || class == TILE_CLASS_CLIFF {
            return false;
        }
        let continents = self.continents();
        let (Some(from), Some(_)) = (continents.area(own), continents.area(target)) else {
            return false;
        };
        let unloads = if !base {
            false
        } else if from.kind == LAND {
            self.areas_related(own, target)
        } else if from.kind == WATER {
            continents.adjacent(own, target)
        } else {
            true
        };
        assert!(own != 0 && target != 0, "both ends have areas");
        assert!(!unloads || base, "the base test holds");
        unloads
    }

    /// Whether areas `a` and `b` are related (`FUN_00607751`): the same area; or, both being
    /// areas, `a` touches an area `n` other than itself that is `b`, or that is not a cliff
    /// area and touches `b`. So a ship's water reaches the land beside it and the land one
    /// step further, through any area but a cliff's.
    pub(crate) fn areas_related(&self, a: u16, b: u16) -> bool {
        if a == b {
            return true;
        }
        if a == 0 || b == 0 {
            return false;
        }
        let continents = self.continents();
        // The original walks `a`'s neighbours from the highest id down; the answer is the same.
        let related = (1..=continents.count()).rev().any(|n| {
            n != a
                && continents.adjacent(a, n)
                && continents.area(n).is_some()
                && (n == b
                    || (continents.area(n).is_some_and(|area| area.kind != CLIFF)
                        && continents.adjacent(b, n)))
        });
        assert!(a != b && a != 0 && b != 0, "distinct areas");
        assert!(usize::from(continents.count()) < crate::continents::AREAS_MAX);
        related
    }
}

#[cfg(test)]
mod tests {
    //! The transport classes' slots 60 and 61 on the small fixture map painted, west to east,
    //! into land, a column of deep water at x = 6, land, a cliff column at x = 8 and land again:
    //! each kind's test answered as its class's override answers it.
    use crate::map::{TILE_CLASS_CLIFF, TILE_CLASS_COUNT, TILE_CLASS_DEEP_WATER};
    use crate::world::tests::Fixture;

    #[test]
    fn transports_take_and_unload_by_their_kinds_rules() {
        let mut fixture = Fixture::new();
        fixture.classes[1].fits = [true; 4];
        // Classes `first` to `first + 3`: a land transport, a helicopter, a ship and a Fortress.
        let first = u16::try_from(fixture.classes.len()).unwrap();
        for kind in crate::transport::KINDS {
            let mut class = fixture.classes[1];
            (class.unit_class, class.transport_capacity, class.unload_range) = (kind, 10, 2.0);
            class.passes = [true; TILE_CLASS_COUNT];
            fixture.classes.push(class);
        }
        let mut world = fixture.world(3);
        for y in 0..world.map().side() {
            world.map_mut().set_class(6, y, TILE_CLASS_DEEP_WATER);
            world.map_mut().set_class(8, y, TILE_CLASS_CLIFF);
        }
        world.analyze_map();
        let mut at = |class: u16, x: f32, y: f32| {
            let id = world.spawn(1, class, x, y, None).unwrap();
            world.index_of(id).unwrap()
        };
        let (soldier, far_soldier) = (at(1, 4.5, 6.5), at(1, 7.5, 6.5));
        let (truck, helicopter) = (at(first, 5.5, 6.5), at(first + 1, 5.5, 5.5));
        let (ship, fortress) = (at(first + 2, 6.5, 6.5), at(first + 3, 4.5, 7.5));
        let area = |x: u32| world.area_at((x, 6));
        assert!(world.areas_related(area(4), area(7)), "across the water");
        assert!(!world.areas_related(area(4), area(9)), "not past the water and the cliff");
        assert!(world.transport_takes(truck, soldier), "one land area");
        assert!(!world.transport_takes(truck, far_soldier), "across the water");
        assert!(world.transport_takes(ship, soldier) && world.transport_takes(ship, far_soldier));
        assert!(world.transport_takes(helicopter, far_soldier), "a helicopter asks no area");
        assert!(world.transport_unloads_at(truck, (4, 6)), "its own land");
        assert!(!world.transport_unloads_at(truck, (7, 6)), "the far land");
        assert!(!world.transport_unloads_at(helicopter, (6, 6)), "not on deep water");
        assert!(!world.transport_unloads_at(helicopter, (8, 6)), "not on a cliff");
        assert!(world.transport_unloads_at(helicopter, (9, 6)), "anywhere else");
        assert!(world.transport_unloads_at(ship, (7, 6)), "the land beside its water");
        assert!(!world.transport_unloads_at(ship, (9, 6)), "not land its water does not touch");
        assert!(!world.transport_unloads_at(ship, (6, 6)), "not on deep water");
        assert!(world.transport_unloads_at(fortress, (4, 6)), "within its reach");
        assert!(!world.transport_unloads_at(fortress, (2, 6)), "past its reach of 2");
    }
}

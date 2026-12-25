//! A land attack sub-group's route (`notes/computer_players.md` 5.2.5 and 5.2.6), read in the
//! decompilation and the disassembly of the user's `Empire Earth.exe`.
//!
//! **The query** (slot 94, `EECPASGLand` 0044bc57): the members' mask (slot 20, 004472a9: every
//! byte set, then each member class's allowance table, slot 10, written over it from the last
//! member, its `IntersectCapabilityMask_0044e4ba` ANDing the record with itself, so the first
//! member's table stands, and kinds 13 and 14 set again), the route weights (slot
//! 21, 00447342), the mask widened by the weights (water kinds 2 and 7..11 when entry 1 is not
//! 1.0, cliffs 3 when entry 5 is not, forest 4 when entry 0 is not), the legs cleared
//! (`EEComplexUnit::ClearWaypoints` 005f3651 on `+0x60`), the old query released (slot 13,
//! `ReleaseRouteQuery` 0045a2a7: cancelled while not done), then a route query
//! (`QueueRouteQuery_004a15e7`: no unit, the owner, the units' position to the task's point,
//! slice 15, the cap from the distances) run by the land route planner
//! (`EEAIGPGModifierLandAttackSubGroupRoutePlanner`, constructor 00414187, vtable 00825cc4),
//! which takes the place of the search's own step cost and acceptance (`FUN_004a65bc`,
//! `FUN_004a65e4`). Its request (`+0x194`) is done (`+0x4c`) at once or when the graph queue
//! finishes it, and then holds the route's sub-sector centres, the start's first.
//!
//! **The planner's acceptance** (0041459a): the mask's byte for the kind, a gate (14) not in
//! the mask passing by the gate test (`FUN_0042e9de`, the owner's); a wall (13) refused when the
//! wall standing on the sub-sector's tile (`FUN_0042e814`) is the owner's or an ally's (the
//! constructor sets `+0x59`); then, on a link with corner records, the search's link test
//! (`HasPassableLink` 0041e5fa), and, with water weighted (entry 1 not 0.0) and both centres on
//! deep or shallow water tiles (classes 1 and 10), a corner side of water kind 2 or 7..11.
//!
//! **The planner's step cost** (004141e8): 10 along a sector row or column, else 14 (no cheaper
//! step inside a sector, unlike the search's own); into a wall, 750 scaled by entry 3,
//! whoever owns it (3750 for the owner's own or an ally's is never reached: the players' table is
//! asked at the sub-sector's `+0x58`, which its constructor 0042e757 sets to 0 and the cut,
//! 0041e9ab to 0041ea39, never fills, so the wall is always the world's);
//! into a gate, 800 scaled by entry 2 (each scaling `fild`, `fmul`, stored as `f32`, `fistp`,
//! unless the weight is 1.0); the influence cost (0041404d: the enemy's influence in the cell
//! of the sub-sector's centre, plus one) times 1.85 and entry 4; the link's corner records from
//! the last, the first with a wall side adding the wall's cost or with
//! a gate side the gate's; then the kind's factor (entry 1 for 2 and
//! 7..11, entry 5 for 3, entry 0 for 4), or ten times for a wall entered from a water sub-sector
//! other than the start; fifty times, unless entry 5 is 0.0 (`+0x58`), for a sub-sector in an
//! area other than the two ends' that touches the start's; at least 1.
//!
//! **The legs** (slot 95, 0045d663): the request's tiles, the first skipped when there are more
//! than two and its sub-sector lies in the units' most common area (slot 46) and is no wall,
//! each one's sub-sector's centre pushed as a leg (`FUN_0045f96b`, slot 101 0045e0ff); then
//! slot 97 (0044bdbf), the query released (slot 13), and the next point (`+0xd0`) the first
//! leg's. **Slot 97** walks the legs: within the units' area (or on land or edge areas), a leg
//! on a gate the owner may pass, after one (entered from inside), or every one of up to seven
//! in a row for a task in mode 3 or of kind 10, is dropped when its link from the previous
//! leg's sub-sector passes no corner that `FUN_00448471` holds; elsewhere, a leg on water the
//! mask refuses (or on cliffs) is a crossing: a transport is asked for (slot 146), and the legs
//! are cut there, the crossing's far point (`+0x22c`) the first leg after it in the last leg's
//! area.
//!
//! **The port** keeps the request in the sub-group: its id, the tiles once done (into the legs'
//! array, at most [`LEGS_MAX`]), and the legs read from them. The planner's enemy is the player
//! the sub-group's task names (`+0x11c`, 00414187; `groups::task_enemy`). A corner side's `+0x58`
//! is as 0 as a wall's own, both being sub-sectors, so the players' table is only ever asked for
//! the world, which it holds. The transport of a crossing (slot 146) is
//! `computer::transport_group`'s, its landing `computer::landing`'s.

use super::groups::SubGroup;
use crate::subsectors::{KINDS, SubSector, kind};
use crate::world::World;
use rts_engine::scalar::{X87, round_ties_even};

/// The planner's weight block (`EECPASGWeights`, fifteen `f32`s at the modifier's `+0xc`).
pub const WEIGHTS: usize = 15;
/// The legs a sub-group keeps **[port]**. The original's vectors grow with the route, the
/// request's as the search ends (004a26e3) and the legs' as they are read (0045d663), and it
/// walks every leg, so a longer route stops the game. The widest map is 74 sectors across, so
/// this is a route that crosses it nearly fourteen times; the longest seen has 26 legs.
pub const LEGS_MAX: usize = 1024;
/// The id a loaded sub-group's query takes: a done one is read as it was; one not done is
/// lost with the graph searches a save drops (the original saves no `+0x194` at all), so the
/// sub-group finds no query (condition 1004 turns its task inactive).
pub const LOADED: u32 = u32::MAX;
/// The influence cost's scale (`DAT_00825cd4`, 1.85) and the gate's cost (`DAT_00825cd8`).
const INFLUENCE_SCALE: f32 = 1.85;
const GATE_COST: f32 = 800.0;
/// A wall's cost (`0x2ee`), whoever owns it.
const WALL_COST: i32 = 750;
/// The draws of the weights near walls and water (`DAT_00826c98`, `DAT_00826c9c`).
const NEAR_WALL: (f32, f32) = (0.02, 0.15);
/// The water weight a crossing between areas takes (`0x3ca3d70a`).
const CROSSING_WEIGHT: f32 = 0.02;
/// The members' speed scale (`DAT_00826ef4`, 1.23).
const BOLDNESS_SCALE: f32 = 1.23;
/// The chances the weights draw against (`DAT_00825504`, 0.15; `DAT_00826ca0`, 0.8).
const WATER_CHANCE: f32 = 0.15;
const SECOND_CHANCE: f32 = 0.8;
/// The epoch from which helicopters ferry (`+0x4e4 < 0xb` skips them).
const HELICOPTER_EPOCH: u8 = 11;
/// The transport fits a member class has (`class+0x601` a helicopter, `+0x603` a ship).
const HELICOPTER: usize = 1;
const SHIP: usize = 2;
/// The gate class (`+0x4b4`, 0x19).
const GATE_CLASS: i32 = crate::behavior::gates::GATE_CLASS;
/// In a row, the legs a task in mode 3 or of kind 10 drops (slot 97: `run < 7`).
const DROPPED_RUN_MAX: u32 = 7;
const _: () = assert!(LEGS_MAX < 1 << 11, "a count in the eleven bits a save has for it");
const _: () =
    assert!(crate::transport::KINDS[SHIP] == 18 && crate::transport::KINDS[HELICOPTER] == 17);

/// The land route planner (`EEAIGPGModifierLandAttackSubGroupRoutePlanner`, 0x5c bytes): its
/// weights (`+0xc`, as bits), the owner's index (`+0x48`), the enemy's (`+0x4c`), the areas
/// of the two ends (`+0x54` the start's, `+0x56` the goal's), whether the fifty-fold area cost
/// is off (`+0x58`, entry 5 being 0.0), and the search's start sub-sector (the goal's `+0x50`).
/// The breach searches' planner (`computer::breach`, vtable 00826efc) replaces the step cost
/// with its own (0044695d), which reads the search's allowance: it keeps that allowance here.
/// The helicopters' planner (`EEAIGPGModifierHelicopterAttackSubGroupRoutePlanner` 00414a85,
/// vtable 00825d0c), with the base's weights alone, costs a step its sectors and the influence
/// (004149bc) and accepts by the mask, the gate test and the link test only (00414a3d).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Planner {
    weights: [u32; WEIGHTS],
    player: u8,
    enemy: Option<u8>,
    areas: (u16, u16),
    free_areas: bool,
    start: u16,
    breach: Option<[bool; KINDS]>,
    flying: bool,
}

impl Planner {
    /// The planner for `player` against `enemy` with `weights`, between the areas `areas`
    /// (00414187: `+0x58` is entry 5 being 0.0, as slot 94 passes it).
    pub fn new(
        weights: &[f32; WEIGHTS],
        (player, enemy): (u8, Option<u8>),
        areas: (u16, u16),
    ) -> Planner {
        assert!(weights.iter().all(|w| w.is_finite()), "finite weights");
        let planner = Planner {
            weights: weights.map(f32::to_bits),
            player,
            enemy,
            areas,
            free_areas: weights[5] == 0.0,
            start: 0,
            breach: None,
            flying: false,
        };
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        planner
    }

    /// The breach searches' planner (`PlanRouteAcrossSubsectors` 00449c96 and
    /// `PlanSubsectorRoute` 0044a450): the base constructor (00414187) with no areas and `+0x58`
    /// clear, its vtable then overwritten with 00826efc, whose step cost (slot 1, 0044695d)
    /// reads the search's allowance `kinds`.
    pub fn breaching(
        weights: &[f32; WEIGHTS],
        (player, enemy): (u8, Option<u8>),
        kinds: [bool; KINDS],
    ) -> Planner {
        let base = Planner { free_areas: false, ..Planner::new(weights, (player, enemy), (0, 0)) };
        let planner = Planner { breach: Some(kinds), ..base };
        assert!(planner.breach.is_some(), "the breach's step cost");
        assert_eq!(planner.areas, (0, 0), "no areas");
        planner
    }

    /// The helicopters' planner (00414a85) with the zero weights their slot 21 gives.
    pub fn flying((player, enemy): (u8, Option<u8>)) -> Planner {
        let base = Planner::new(&[0.0; WEIGHTS], (player, enemy), (0, 0));
        let planner = Planner { flying: true, ..base };
        assert!(planner.breach.is_none(), "no breach to cost");
        assert!(planner.free_areas, "no area costs more");
        planner
    }

    /// The planner of a search that starts at sub-sector `start`.
    pub(crate) fn starting_at(self, start: u16) -> Planner {
        assert!(start != 0, "a start sub-sector");
        let planner = Planner { start, ..self };
        assert_eq!(planner.player, self.player, "the same owner");
        planner
    }

    fn weight(&self, entry: usize) -> f32 {
        assert!(entry < WEIGHTS, "an entry of the block");
        let weight = f32::from_bits(self.weights[entry]);
        assert!(weight.is_finite(), "finite weights");
        weight
    }
}

/// A finished query's route as it is delivered (`+0xc` of the request): its id and the
/// sub-sector centres, the start's first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    pub id: u32,
    pub count: u16,
    pub tiles: [(u16, u16); LEGS_MAX],
}

impl Found {
    pub const EMPTY: Found = Found { id: 0, count: 0, tiles: [(0, 0); LEGS_MAX] };
}

/// Whether `kind` is water: 2, or 7..11.
fn watery(kind: u8) -> bool {
    let water = kind == kind::WATER || (kind::SHALLOW..=11).contains(&kind);
    assert!(!water || kind != kind::LAND, "land is no water");
    assert!(!water || kind < kind::BUILDING, "below the blocked kinds");
    water
}

/// `cost` scaled by `weight` as the planner scales (`fild`, `fmul`, `fstp dword`, `fistp`),
/// unless the weight is 1.0.
fn scaled(cost: i32, weight: f32) -> i32 {
    assert!(cost.unsigned_abs() < 1 << 24, "an exact cost");
    if weight == 1.0 {
        return cost;
    }
    #[allow(clippy::cast_precision_loss, reason = "exact below 2^24, checked above")]
    let product = cost as f32 * weight;
    let rounded = round_ties_even(product);
    assert!(weight != 1.0, "scaled only by another weight");
    rounded
}

impl World<'_> {
    /// A finished land query's route (`route`, goal end first) into its request: its sub-sector
    /// centres, [`LEGS_MAX`] at most, the start's first (`CreateAutoWaypointGoals_004a26e3`
    /// with no unit). A query done inside its own request (`fresh`) waits in `land_found` for
    /// the sub-group asking; a queued one goes to the sub-group holding it, if one still does.
    pub(crate) fn deliver_land_route(&mut self, id: u32, route: &[u16], fresh: bool) {
        assert!(id != 0, "a request's id");
        let mut found = Found { id, ..Found::EMPTY };
        // A sub-sector a building's recut took away while the query waited in the queue is left
        // out, as the reader leaves out a tile with none **[port: the original reads the record
        // freed]**.
        let centres = route.iter().rev().filter_map(|serial| self.graph.get(*serial));
        let mut count = 0usize;
        for record in centres {
            crate::room::push("land route's legs", &mut found.tiles, &mut count, record.center);
        }
        found.count = u16::try_from(count).expect("bounded");
        if fresh {
            self.land_found = found;
            return;
        }
        if let Some(sub) = self.groups.heads_mut().find(|s| s.query == id && !s.done) {
            take_found(sub, &found);
        }
        assert!(usize::from(found.count) <= route.len().min(LEGS_MAX), "the route's tiles");
    }

    /// A gate's cost: 800, or `weight × 800` stored as `f32` and rounded.
    fn gate_cost(planner: &Planner) -> i32 {
        let weight = planner.weight(2);
        let cost = if weight == 1.0 { 800 } else { round_ties_even(weight * GATE_COST) };
        assert!(weight != 1.0 || cost == 800, "the unscaled cost");
        cost
    }

    /// The influence cost (0041404d with its third argument clear): the enemy's influence in
    /// the cell of `into`'s centre (`InfluenceGridValueAt_00414bcb`), plus one.
    fn influence_cost(&self, planner: &Planner, into: &SubSector) -> u32 {
        let centre = (u32::from(into.center.0), u32::from(into.center.1));
        let cell = super::influence::cell_of(centre);
        let value = planner.enemy.map_or(0, |enemy| super::influence::player_at(self, enemy, cell));
        assert!(cell.0 <= centre.0 && cell.1 <= centre.1, "a cell of the tile");
        value.wrapping_add(1)
    }

    /// The planner's step cost from sub-sector `from` into `into` (004141e8; the breach
    /// planner's, 0044695d, when it is one).
    pub(crate) fn planner_edge_cost(&self, planner: &Planner, from: u16, into: &SubSector) -> u32 {
        if let Some(kinds) = &planner.breach {
            return self.breach_edge_cost(kinds, from, into);
        }
        let source = *self.graph.get(from).expect("a node's sub-sector");
        let straight = source.sector.0 == into.sector.0 || source.sector.1 == into.sector.1;
        let mut cost: i32 = if straight { 10 } else { 14 };
        if planner.flying {
            // The influence times entry 4 (`+0x1c`), without land's 1.85.
            let product =
                X87::load_double(f64::from(self.influence_cost(planner, into))) * planner.weight(4);
            cost += round_ties_even(product.store());
            return u32::try_from(cost.max(1)).expect("at least one");
        }
        if into.kind == kind::WALL {
            cost += scaled(WALL_COST, planner.weight(3));
        } else if into.kind == kind::GATE {
            cost += Self::gate_cost(planner);
        }
        let influence = self.influence_cost(planner, into);
        if influence != 0 {
            let product =
                X87::load_double(f64::from(influence)) * INFLUENCE_SCALE * planner.weight(4);
            cost += round_ties_even(product.store());
        }
        let kind_of = |serial: u16| self.graph.get(serial).map_or(0, |s| s.kind);
        for corner in into.corners().iter().filter(|c| c.neighbour == from).rev() {
            let (first, second) = (kind_of(corner.sides.0), kind_of(corner.sides.1));
            if first == kind::WALL || second == kind::WALL {
                cost += scaled(WALL_COST, planner.weight(3));
                break;
            }
            if first == kind::GATE || second == kind::GATE {
                cost += Self::gate_cost(planner);
                break;
            }
        }
        cost = match into.kind {
            k if watery(k) => scaled(cost, planner.weight(1)),
            kind::CLIFF => scaled(cost, planner.weight(5)),
            kind::FOREST => scaled(cost, planner.weight(0)),
            kind::WALL if planner.start != from && watery(source.kind) => cost * 10,
            _ => cost,
        };
        if !planner.free_areas {
            let area = self.area_at((u32::from(into.center.0), u32::from(into.center.1)));
            let (start, goal) = planner.areas;
            if area != goal && area != start && self.continents().adjacent(area, start) {
                cost *= 50;
            }
        }
        let cost = u32::try_from(cost.max(1)).expect("at least one");
        assert!(cost >= 1, "a step costs");
        assert!(from != 0, "a node's sub-sector");
        cost
    }

    /// The breach planner's step cost (0044695d, disassembled) from `from` into `into` with the
    /// search's allowance `kinds`: 10 along a sector row or column, else 14; twice that into a
    /// wall; twice again when a corner record of the link (`into`'s, keyed by `from`, from the
    /// last) has a wall side whose other side is a wall or not allowed; at least 1. No gate,
    /// influence or kind factor.
    fn breach_edge_cost(&self, kinds: &[bool; KINDS], from: u16, into: &SubSector) -> u32 {
        let source = *self.graph.get(from).expect("a node's sub-sector");
        let straight = source.sector.0 == into.sector.0 || source.sector.1 == into.sector.1;
        let mut cost: u32 = if straight { 10 } else { 14 };
        if into.kind == kind::WALL {
            cost *= 2;
        }
        let kind_of = |serial: u16| self.graph.get(serial).map_or(0, |s| s.kind);
        let blocked = |side: u8, other: u8| {
            side == kind::WALL && (other == kind::WALL || !kinds[usize::from(other)])
        };
        for corner in into.corners().iter().filter(|c| c.neighbour == from).rev() {
            let (first, second) = (kind_of(corner.sides.0), kind_of(corner.sides.1));
            if blocked(first, second) || blocked(second, first) {
                cost *= 2;
                break;
            }
        }
        let cost = cost.max(1);
        assert!(cost >= 10, "a step costs at least a straight one");
        assert!(cost <= 56, "doubled twice at most");
        cost
    }

    /// Whether the planner's search may step from sub-sector `from` into `into` (0041459a).
    pub(crate) fn planner_enters(
        &self,
        planner: &Planner,
        kinds: &[bool; KINDS],
        into: &SubSector,
        from: u16,
    ) -> bool {
        let allowed = kinds[usize::from(into.kind)]
            || (into.kind == kind::GATE && self.gate_passes(into, planner.player));
        if !allowed {
            return false;
        }
        if into.kind == kind::WALL && !planner.flying {
            let friendly = self.blocker_on(into, kind::WALL).is_some_and(|owner| {
                owner == planner.player || !self.at_war(planner.player, owner)
            });
            if friendly {
                return false;
            }
        }
        let mut corners = into.corners().iter().filter(|c| c.neighbour == from).peekable();
        if corners.peek().is_none() {
            return true;
        }
        let side = |serial: u16| self.graph.get(serial).map_or(0, |s| s.kind);
        let passes = |serial: u16| kinds[usize::from(side(serial))];
        if !corners.clone().any(|c| passes(c.sides.0) || passes(c.sides.1)) {
            return false;
        }
        let on_water = |tile: (u16, u16)| {
            let class = self.map().tile(tile.0.into(), tile.1.into()).map(|t| t.class);
            class.is_some_and(|c| c == crate::map::TILE_CLASS_DEEP_WATER || c == 10)
        };
        let source = self.graph.get(from).map_or((u16::MAX, u16::MAX), |s| s.center);
        if planner.flying || planner.weight(1) == 0.0 || !on_water(into.center) || !on_water(source)
        {
            return true;
        }
        let beside = corners.any(|c| watery(side(c.sides.0)) || watery(side(c.sides.1)));
        assert!(allowed, "accepted by kind first");
        beside
    }

    /// The first wall (13) or gate (14) unit on the tile at `sub`'s centre
    /// (`FUN_0042e814`): for a wall, a unit of a wall class that is no gate; for a gate, a
    /// unit of the gate class. Its owner, all its callers ask, or `None`. No hit points are
    /// asked, so a piece replaced this tick still counts, dead but not yet deleted, while the
    /// new one is on no tile ([`World::replaced_on`]).
    fn blocker_on(&self, sub: &SubSector, wanted: u8) -> Option<u8> {
        assert!(wanted == kind::WALL || wanted == kind::GATE, "walls and gates");
        let mut listed = crate::lookup::tile_units();
        let tile = (u32::from(sub.center.0), u32::from(sub.center.1));
        let count = self.listed_on(tile, &mut listed);
        let blocks = |unit: &crate::units::Unit| {
            let gate = self.class_of(unit).unit_class == GATE_CLASS;
            if wanted == kind::GATE { gate } else { !gate && self.is_wall_piece(unit.class) }
        };
        let found = listed[..count].iter().map(|at| self.units()[crate::map::index(*at)]);
        let found = found.chain(self.replaced_on(tile)).find(|unit| blocks(unit));
        assert!(count <= crate::lookup::TILE_UNITS_MAX, "a bounded list");
        found.map(|unit| unit.owner)
    }

    /// `FUN_00448471` on the sub-sector `serial` for `player`: true unless it is a building,
    /// wall or gate sub-sector on whose centre tile, among the units with hit points in list
    /// order, an enemy's blocking building stands, or the last wall or gate looked at is the
    /// player's own or an ally's.
    fn corner_holds(&self, player: u8, serial: u16) -> bool {
        let Some(sub) = self.graph.get(serial) else { return true };
        if ![kind::BUILDING, kind::WALL, kind::GATE].contains(&sub.kind) {
            return true;
        }
        let mut listed = crate::lookup::tile_units();
        let tile = (u32::from(sub.center.0), u32::from(sub.center.1));
        let count = self.listed_on(tile, &mut listed);
        let mut holds = true;
        for at in &listed[..count] {
            let unit = self.units()[crate::map::index(*at)];
            if unit.hit_points == 0 {
                continue;
            }
            let class = self.class_of(&unit);
            let enemy = unit.owner != player && self.at_war(player, unit.owner);
            if !self.is_wall_piece(unit.class) && class.unit_class != GATE_CLASS {
                if crate::units::is_building(class) && class.blocks && enemy {
                    holds = false;
                    break;
                }
                holds = true;
            } else {
                holds = enemy;
                if !holds {
                    break;
                }
            }
        }
        assert!(count <= crate::lookup::TILE_UNITS_MAX, "a bounded list");
        holds
    }
}

/// The members' mask (slot 20, `RefreshCapabilityFlags` 004472a9, disassembled): every kind;
/// then, for each member from the last, its class's allowance table (slot 10) is written over
/// the mask's own record (`+0x160`, the table's `memset` first) and the record is ANDed with
/// itself (`IntersectCapabilityMask_0044e4ba` with `ecx` and its argument both `+0x160`), so the
/// first member's table is what remains; then kinds 13 and 14 set.
///
/// With nobody left it is the mask last made ([`keep_mask`], [`renew_mask`]), as slots 94, 122 and
/// 5007 read the cache.
pub(super) fn mask(world: &World<'_>, sub: &SubGroup) -> [bool; KINDS] {
    if sub.members.is_empty() {
        return core::array::from_fn(|kind| sub.passed >> kind & 1 == 1);
    }
    let mut kinds = [true; KINDS];
    for member in sub.members.iter().rev() {
        let Some(unit) = world.unit(member.id) else { continue };
        let gate_family = world.rules.catalog.in_set(crate::routes::GATE_SET, unit.class);
        kinds = crate::routes::allowance(world.kind(unit.owner, unit.class), gate_family);
    }
    (kinds[usize::from(kind::WALL)], kinds[usize::from(kind::GATE)]) = (true, true);
    assert!(kinds[usize::from(kind::WALL)] && kinds[usize::from(kind::GATE)], "set last");
    assert!(sub.members.len() <= super::groups::MEMBERS_MAX, "a bounded sub-group");
    kinds
}

/// Slot 96's run of slot 20 where it is called only while somebody is left (0045d911, 0045ef65):
/// the members' mask is made again, and an emptied sub-group keeps its last.
pub(super) fn keep_mask(world: &World<'_>, sub: &mut SubGroup) {
    if sub.members.iter().any(|member| world.unit(member.id).is_some()) {
        sub.passed = passed(mask(world, sub));
    }
    assert!(sub.passed < 1 << KINDS, "a bit a kind");
}

/// Slot 96's run of slot 20 at state 1001's entry, which asks for no member (0045be47, 004427bf,
/// 0044659b, 00447c57, 0044e93d): with nobody, no table is written over the `memset` of 1
/// (004472bd), so every kind is open.
pub(super) fn renew_mask(world: &World<'_>, sub: &mut SubGroup) {
    if sub.members.is_empty() {
        sub.passed = passed([true; KINDS]);
    }
    keep_mask(world, sub);
}

/// A mask as a bit a kind.
fn passed(kinds: [bool; KINDS]) -> u32 {
    let bits = (0..).zip(kinds).fold(0, |bits, (kind, open)| bits | u32::from(open) << kind);
    assert!(bits >> kind::WALL & 1 == 1, "walls are always let through");
    assert!(bits < 1 << KINDS, "a bit a kind");
    bits
}

/// The tallies of the members that the weights read: helicopter fits (`+0x601`, while `+0x248`
/// is clear, [`SubGroup::grounded`]), ship fits (`+0x603`), forest walkers
/// (`+0x617`), and the sum of their boldness (`+0x64`) times 1.23.
fn tallies(world: &World<'_>, sub: &SubGroup) -> (u32, u32, u32, f32) {
    let (mut helicopters, mut ships, mut forest, mut boldness) = (0u32, 0u32, 0u32, 0.0f32);
    for member in sub.members.iter().rev() {
        let Some(unit) = world.unit(member.id) else { continue };
        let class = world.class_of(unit);
        helicopters += u32::from(class.fits[HELICOPTER] && !sub.grounded);
        ships += u32::from(class.fits[SHIP]);
        forest += u32::from(class.passes_trees);
        boldness = (X87::load(member.boldness.value()) * BOLDNESS_SCALE + boldness).store();
    }
    assert!(ships <= sub.count(), "members only");
    assert!(helicopters <= sub.count() && forest <= sub.count());
    (helicopters, ships, forest, boldness)
}

/// The route weights (slot 21, `ComputeRouteWeights` 00447342) from `start` to `goal`, with
/// the members' `mask`: fifteen 1.0s, entry 6 zero, entry 3 the aggressiveness measure and
/// entry 2 the willingness (slots 22 and 15, `measures` draws them in that order); with entry 3
/// at 1.0, a start sub-sector beside a wall and beside water draws `U(0.02, 0.15)` into entries
/// 3 and 2. Then, between two tiles of one area, ship fits and a post of none or a region draw
/// against 0.15 (and 0.8 after the wall draws) for the water weight (entry 1), and from epoch
/// 11 helicopter fits draw against 0.15 for the cliff weight (entry 5); between two areas the
/// water weight is 0.02, and the cliff weight 0.0 from epoch 11 with helicopter fits. A water
/// weight not 1.0 becomes 0.0 when the members pass water, else at least 0.02; forest walkers
/// all make entry 0 zero.
pub(super) fn weights(
    world: &mut World<'_>,
    (sub, player, mask): (&SubGroup, u8, &[bool; KINDS]),
    (start, goal): ((u16, u16), (u16, u16)),
    measures: (f32, f32),
) -> [f32; WEIGHTS] {
    let tile = |t: (u16, u16)| (u32::from(t.0), u32::from(t.1));
    let (start_area, goal_area) = (world.area_at(tile(start)), world.area_at(tile(goal)));
    let mut weights = [1.0f32; WEIGHTS];
    weights[6] = 0.0;
    (weights[3], weights[2]) = measures;
    let mut drew = false;
    if weights[3] == 1.0 && near_wall_and_water(world, tile(start)) {
        weights[3] = world.random_range(NEAR_WALL.0, NEAR_WALL.1);
        weights[2] = world.random_range(NEAR_WALL.0, NEAR_WALL.1);
        drew = true;
    }
    let (helicopters, ships, forest, mut boldness) = tallies(world, sub);
    #[allow(clippy::cast_precision_loss, reason = "a bounded sub-group's members")]
    let members = sub.count() as f32;
    let epoch = world.player_state(player).epoch;
    if goal_area == start_area {
        let post = sub.post == super::groups::POST_NONE || sub.post == super::groups::POST_REGION;
        if epoch > 0
            && ships != 0
            && post
            && world.random_quotient() > WATER_CHANCE
            && (!drew || world.random_quotient() > SECOND_CHANCE)
            && boldness != 0.0
        {
            boldness /= members;
            weights[1] = (1.0 - boldness).max(0.0);
        }
        if epoch >= HELICOPTER_EPOCH
            && helicopters != 0
            && world.random_quotient() > WATER_CHANCE
            && boldness != 0.0
        {
            // `1.0 - local_c / n` on the stack, stored once.
            weights[5] = (1.0 - X87::load(boldness) / members).store().max(0.0);
        }
    } else {
        weights[1] = CROSSING_WEIGHT;
        if epoch >= HELICOPTER_EPOCH && helicopters != 0 {
            weights[5] = 0.0;
        }
    }
    if weights[1] != 1.0 {
        if mask[usize::from(kind::WATER)] {
            weights[1] = 0.0;
        } else if weights[1] == 0.0 {
            weights[1] = CROSSING_WEIGHT;
        }
    }
    if forest == sub.count() {
        weights[0] = 0.0;
    }
    assert!(weights.iter().all(|w| w.is_finite() && *w >= 0.0), "weights are not negative");
    assert!(weights[6] == 0.0, "entry 6 cleared");
    weights
}

/// Whether the sub-sector at `tile` has, among its neighbours from the last, a wall (13) and a
/// water one (2 or 7..11), as the weights look for them (a neighbour taken as the wall is not
/// looked at for water).
fn near_wall_and_water(world: &mut World<'_>, tile: (u32, u32)) -> bool {
    world.ensure_sub_sectors();
    let serial = world.sub_sector_at(tile);
    let Some(sub) = world.graph.get(serial).copied().filter(|_| serial != 0) else {
        return false;
    };
    let (mut wall, mut water) = (false, false);
    for neighbour in sub.neighbours().iter().rev() {
        let Some(next) = world.graph.get(*neighbour) else { continue };
        if !wall && next.kind == kind::WALL {
            wall = true;
            continue;
        }
        water |= watery(next.kind);
    }
    assert!(serial != 0, "a sub-sector");
    assert!(sub.neighbours().len() <= crate::subsectors::NEIGHBOURS_MAX);
    wall && water
}

/// The query (slot 94, 0044bc57) from the units' position `start` to the task's point `goal`
/// for `player` against `enemy`: the legs cleared, the old query released, the mask widened by
/// the weights, and the planner's search queued with a new request id; a search done at once
/// leaves its route in the sub-group. An end off the map, as the place of a target a Time Warp
/// has taken is (`task_target::OFF_MAP`), has no area for the planner, and the search goes to the
/// nearest tile of the map's edge (`FUN_004a668a`, from 004a1681). A tile of the map with no
/// sub-sector gets no query **[port: the original reads the null record]**. Without `measures` the query is the
/// helicopters'.
pub(super) fn query(
    world: &mut World<'_>,
    sub: &mut SubGroup,
    (player, enemy): (u8, Option<u8>),
    (start, goal): ((u16, u16), (u16, u16)),
    measures: Option<(f32, f32)>,
) {
    let mut kinds = mask(world, sub);
    // The helicopters' query (slot 94, 004466bb) takes the mask as it is.
    let weights =
        measures.map(|measures| weights(world, (sub, player, &kinds), (start, goal), measures));
    if let Some(weights) = &weights {
        if weights[1] != 1.0 {
            for water in [kind::WATER, kind::SHALLOW, 8, 9, 10, 11] {
                kinds[usize::from(water)] = true;
            }
        }
        kinds[usize::from(kind::CLIFF)] |= weights[5] != 1.0;
        kinds[usize::from(kind::FOREST)] |= weights[0] != 1.0;
    }
    (sub.legs, sub.found, sub.done) = (0, 0, false);
    release(world, sub);
    let tile = |t: (u16, u16)| (u32::from(t.0), u32::from(t.1));
    let areas = (world.area_at(tile(start)), world.area_at(tile(goal)));
    let planner = match &weights {
        Some(weights) => Planner::new(weights, (player, enemy), areas),
        None => Planner::flying((player, enemy)),
    };
    let id = world.number_route_query();
    world.land_found = Found::EMPTY;
    let ends = [start, goal].map(super::task_target::original_tile);
    let waits = world.land_route_query((player, id), (ends[0], ends[1]), kinds, planner);
    if waits.is_some() {
        sub.query = id;
    }
    if waits == Some(false) {
        let found = core::mem::replace(&mut world.land_found, Found::EMPTY);
        if found.id == id {
            take_found(sub, &found);
        }
    }
    assert!(waits.is_none() || sub.query == id, "a query held");
    assert!(sub.legs == 0, "the legs cleared");
}

/// Slot 13 (`ReleaseRouteQuery` 0045a2a7): a query not done is cancelled
/// (`EEPathManager::CancelAutoPathRequest`); the request is let go either way.
pub(super) fn release(world: &mut World<'_>, sub: &mut SubGroup) {
    let query = sub.query;
    if query != 0 && query != LOADED && !sub.done {
        world.cancel_group_route(query);
    }
    sub.query = 0;
    assert!(query == 0 || query == LOADED || !world.group_route_queued(query), "dropped");
    assert!(sub.query == 0, "released");
}

/// A finished request's route into the sub-group.
fn take_found(sub: &mut super::groups::Head, found: &Found) {
    assert!(usize::from(found.count) <= LEGS_MAX, "a bounded route");
    sub.route = found.tiles;
    (sub.found, sub.done) = (found.count, true);
    assert!(sub.done, "done");
}

/// What a load leaves of the sub-groups' route queries, as `crate::save::rebuild_derived` has
/// it: their ids, which no save keeps, become [`LOADED`].
pub(crate) fn forget_query_ids(world: &mut World<'_>) {
    for sub in world.groups.heads_mut().filter(|s| s.query != 0) {
        sub.query = LOADED;
    }
    assert!(world.groups.heads_mut().all(|s| [0, LOADED].contains(&s.query)), "ids forgotten");
    assert!(world.routes().searches().is_empty(), "with no graph search left to deliver");
}

/// What a load makes of the sub-groups' masks, which no save keeps, as
/// `crate::save::rebuild_derived` has it: slot 96 makes those of the members again (0045dbd9), and
/// one with nobody left has the constructor's, every kind shut (00459563).
pub(crate) fn masks_as_loaded(world: &mut World<'_>) {
    for (player, slot) in super::groups::store::Groups::slots() {
        for place in 0..super::groups::SUBS {
            let at = (player, slot, place);
            if !world.groups.view(at).occupied() {
                continue;
            }
            let mut sub = world.groups.sub(at);
            sub.passed = 0;
            keep_mask(world, &mut sub);
            let head = world.groups.head_mut(at).expect("an occupied place");
            head.passed = sub.passed;
            assert!(sub.count() > 0 || sub.passed == 0, "nobody's");
        }
    }
}

/// Whether the sub-group holds no query (condition 1004 then turns its task inactive): none
/// asked, or one not done that a load lost.
pub(super) fn missing(sub: &SubGroup) -> bool {
    let missing = sub.query == 0 || (sub.query == LOADED && !sub.done);
    assert!(!missing || !done(sub), "a done query is held");
    assert!(sub.query != 0 || !sub.done, "a done request is held");
    missing
}

/// Whether the sub-group's query still waits for its search, which a land one's record says
/// (0044c324, by 0044e57e): the load then plans the route again.
pub(super) fn waiting(sub: &super::groups::Head) -> bool {
    let waiting = sub.query != 0 && sub.query != LOADED && !sub.done;
    assert!(!waiting || sub.found == 0, "no route found yet");
    waiting
}

/// Whether the sub-group's query is done (condition 1004's test of `+0x194 + 0x4c`).
pub(super) fn done(sub: &SubGroup) -> bool {
    let done = sub.query != 0 && sub.done;
    assert!(!done || usize::from(sub.found) <= LEGS_MAX, "a bounded route");
    assert!(!sub.done || sub.query != 0, "a done request is held");
    done
}

/// Where slot 97 found the legs to cross water: the leg there (`+0x224`, the legs cut before
/// it), the leg before it (or none), and the far point (`+0x22c`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Crossing {
    pub water: (u16, u16),
    pub before: Option<(u16, u16)>,
    pub far: (u16, u16),
    /// The far point of a crossing by sea: the first later leg in a land area other than the
    /// water's, else the last leg.
    pub far_sea: (u16, u16),
}

/// Slot 95 (0045d663): the request's tiles read into legs, then slot 97's walk; the query is
/// released. Returns where the route crosses water, if it does; a helicopter sub-group's slot 97
/// does nothing (`DoNothing_005248d4`), so its legs stay whole.
pub(super) fn read(
    world: &mut World<'_>,
    sub: &mut SubGroup,
    (player, flies): (u8, bool),
) -> Option<Crossing> {
    assert!(done(sub), "a done query");
    world.ensure_sub_sectors();
    let found = usize::from(sub.found);
    let tile = |t: (u16, u16)| (u32::from(t.0), u32::from(t.1));
    let mut first = 0;
    if found > 2 {
        let serial = world.sub_sector_at(tile(sub.route[0]));
        let start = world.graph.get(serial).copied().filter(|_| serial != 0);
        let area = super::groups::most_common_area(world, &sub.members);
        if start.is_some_and(|s| s.area == area && s.kind != kind::WALL) {
            first = 1;
        }
    }
    let mut legs = 0usize;
    for at in first..found {
        let serial = world.sub_sector_at(tile(sub.route[at]));
        // A tile left with no sub-sector by a recut is skipped [port: the original reads the
        // null record].
        let Some(leg) = world.graph.get(serial).filter(|_| serial != 0) else { continue };
        sub.route[legs] = leg.center;
        legs += 1;
    }
    sub.route[legs..].fill((0, 0));
    sub.legs = u16::try_from(legs).expect("a bounded route");
    let crossing = if flies { None } else { plan(world, sub, player) };
    release(world, sub);
    (sub.found, sub.done) = (0, false);
    assert!(usize::from(sub.legs) <= LEGS_MAX, "bounded legs");
    assert!(sub.query == 0, "released");
    crossing
}

/// Slot 97 (`RecomputeRoutePlan` 0044bdbf): the legs walked from the first, dropping the
/// gate legs and those after a gate as read above, and cut at the first leg out of the units'
/// area that lies on water the mask refuses, or on cliffs; returns that crossing.
fn plan(world: &World<'_>, sub: &mut SubGroup, player: u8) -> Option<Crossing> {
    let area = super::groups::most_common_area(world, &sub.members);
    let water_mask = mask(world, sub);
    let tile = |t: (u16, u16)| (i32::from(t.0), i32::from(t.1));
    let last_area =
        sub.legs.checked_sub(1).map(|l| world.record_at(tile(sub.route[usize::from(l)])));
    let (mut inside, mut run, mut current) = (false, 0u32, 0u16);
    let mut at = 0usize;
    for _ in 0..LEGS_MAX * 2 {
        let legs = usize::from(sub.legs);
        if at >= legs {
            break;
        }
        let previous = current;
        let point = sub.route[at];
        current = world.sub_sector_at((u32::from(point.0), u32::from(point.1)));
        let Some(here) = world.graph.get(current).copied().filter(|_| current != 0) else {
            at += 1;
            continue;
        };
        let record = world.record_at(tile(point));
        let record_kind = world.continents().area(record).map_or(0, |a| a.kind);
        let ours = record == area
            || record_kind == crate::continents::LAND
            || record_kind == crate::continents::EDGE;
        if !ours {
            let passes = (record_kind == crate::continents::WATER
                && water_mask[usize::from(kind::WATER)])
                || (record_kind == crate::continents::CLIFF
                    && water_mask[usize::from(kind::CLIFF)]);
            if passes {
                at += 1;
                continue;
            }
            return Some(cut(world, sub, at, last_area));
        }
        let walkable =
            here.kind == kind::LAND || (7..=10).contains(&here.kind) || here.kind == kind::GATE;
        if walkable && at != 0 && at + 2 < legs {
            let dropping = if here.kind == kind::GATE {
                let gate = world.blocker_on(&here, kind::GATE);
                let friendly = gate.is_some_and(|o| o == player || !world.at_war(player, o));
                inside |= friendly;
                friendly
            } else if sub.mode == 3 || sub.kind == 10 {
                run < DROPPED_RUN_MAX
            } else {
                core::mem::take(&mut inside)
            };
            if dropping && link_holds(world, player, previous, &here, current) {
                sub.route.copy_within(at + 1..legs, at);
                sub.route[legs - 1] = (0, 0);
                sub.legs -= 1;
                run += 1;
                continue;
            }
            run = 0;
        }
        at += 1;
    }
    assert!(usize::from(sub.legs) <= LEGS_MAX, "bounded legs");
    assert!(at <= LEGS_MAX, "walked within the legs");
    None
}

/// Whether a dropped leg's link holds (slot 97): with a previous sub-sector, none of `here`'s
/// corner records keyed by it has a side `FUN_00448471` holds, from the last; without one, none
/// of its corner records at all.
fn link_holds(world: &World<'_>, player: u8, previous: u16, here: &SubSector, serial: u16) -> bool {
    let corners = here.corners().iter().filter(|c| previous == 0 || c.neighbour == previous);
    let mut holds = true;
    for corner in corners.rev() {
        if world.corner_holds(player, corner.sides.0) || world.corner_holds(player, corner.sides.1)
        {
            holds = false;
            break;
        }
    }
    assert!(serial != 0, "a leg's sub-sector");
    assert!(here.corners().len() <= crate::subsectors::CORNERS_MAX);
    holds
}

/// The crossing at leg `at`: its far point the first leg from it on, itself among them (0044c155),
/// in the last leg's area, and the legs cut there.
fn cut(world: &World<'_>, sub: &mut SubGroup, at: usize, last_area: Option<u16>) -> Crossing {
    let legs = usize::from(sub.legs);
    assert!(at < legs, "a leg to cut at");
    let tile = |t: (u16, u16)| (i32::from(t.0), i32::from(t.1));
    let far = sub.route[at..legs]
        .iter()
        .copied()
        .find(|leg| Some(world.record_at(tile(*leg))) == last_area)
        .unwrap_or(sub.route[legs - 1]);
    let water = world.record_at(tile(sub.route[at]));
    let far_sea = sub.route[at + 1..legs]
        .iter()
        .copied()
        .find(|leg| {
            let record = world.record_at(tile(*leg));
            let land = |a: &crate::continents::Area| a.kind == crate::continents::LAND;
            record != water && world.continents().area(record).is_some_and(land)
        })
        .unwrap_or(sub.route[legs - 1]);
    let before = at.checked_sub(1).map(|b| sub.route[b]);
    let crossing = Crossing { water: sub.route[at], before, far, far_sea };
    sub.route[at..].fill((0, 0));
    sub.legs = u16::try_from(at).expect("a bounded route");
    assert!(usize::from(sub.legs) == at, "cut at the crossing");
    crossing
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::computer::groups::Head;

    /// The query for a target off the map walks to the tile of the map's edge nearest the
    /// original's (-10000, -10000), as one asked for that tile does, and not to the far side.
    #[test]
    fn a_goal_off_the_map_comes_to_its_nearest_edge() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        let mut world = fixture.world(1);
        let member = world.spawn(1, 1, 16.5, 16.5, None).unwrap();
        let off = super::super::task_target::OFF_MAP;
        let edge = crate::closest_tile::snapped(world.map(), (-10_000, -10_000)).unwrap();
        assert!(edge.0 + edge.1 < 2 * 16, "on the near side");
        let edge = (u16::try_from(edge.0).unwrap(), u16::try_from(edge.1).unwrap());
        let routes = [off, edge].map(|goal| {
            let mut sub = SubGroup::manned(Head::EMPTY, &[member]);
            query(&mut world, &mut sub, (1, Some(2)), ((16, 16), goal), None);
            assert!(sub.query != 0, "asked");
            if !sub.done {
                world.complete_group_route(sub.query);
                let found = core::mem::replace(&mut world.land_found, Found::EMPTY);
                take_found(&mut sub, &found);
            }
            assert!(sub.found > 0, "a route");
            (sub.route, sub.found)
        });
        assert_eq!(routes[0], routes[1], "the same way");
    }

    /// A route of `steps` sub-sectors as it is delivered.
    fn delivered(steps: usize) -> Found {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        let mut world = fixture.world(1);
        world.ensure_sub_sectors();
        let [a, b] = [10, 17].map(|x| world.sub_sector_at((x, 17)));
        let mut route = std::vec![a; steps];
        route[0] = b;
        world.deliver_land_route(7, &route, true);
        let goal = world.graph.get(b).unwrap().center;
        let found = world.land_found;
        assert_eq!(found.tiles[steps - 1], goal, "to the goal's end");
        found
    }

    /// Every step of a route is kept, the goal's last, past the 255 a byte counts, which the port
    /// kept until 2026-12-25.
    #[test]
    fn a_long_route_is_kept_to_its_goal() {
        assert_eq!(delivered(256).count, 256, "one more than were kept");
        assert_eq!(usize::from(delivered(LEGS_MAX).count), LEGS_MAX, "a full one");
    }

    /// A route of one step more stops the game, rather than leave its sub-group short of the goal.
    #[test]
    #[should_panic(expected = "the land route's legs are full")]
    fn a_longer_route_stops_the_game() {
        delivered(LEGS_MAX + 1);
    }

    /// The planner's scaling (004141e8's `fild`, `fmul`, `fstp dword`, `fistp`): a weight of
    /// 1.0 leaves the cost, another rounds the `f32` product to the nearest, ties to even.
    #[test]
    fn costs_scale_as_the_planner_rounds() {
        assert_eq!(scaled(750, 1.0), 750);
        assert_eq!(scaled(750, 0.5), 375);
        assert_eq!(scaled(5, 0.5), 2, "2.5 to even");
        assert_eq!(scaled(7, 0.5), 4, "3.5 to even");
        assert_eq!(scaled(3750, 0.02), 75);
        assert!(watery(2) && watery(7) && watery(11) && !watery(1) && !watery(12));
    }

    /// The step cost on a flat map: 10 along a sector row, 14 across (none of the search's
    /// cheaper step inside a sector), plus the influence cost (one, with no enemy units)
    /// times 1.85; a forest weight scales the whole step into forest only.
    #[test]
    fn a_step_costs_ten_or_fourteen_and_the_influence() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        let mut world = fixture.world(1);
        world.ensure_sub_sectors();
        let weights = [1.0f32; WEIGHTS];
        let planner = Planner::new(&weights, (1, Some(2)), (1, 1));
        let at = |world: &World<'_>, x: u32, y: u32| world.sub_sector_at((x, y));
        let (a, b, c) = (at(&world, 10, 17), at(&world, 17, 17), at(&world, 17, 24));
        assert!(a != 0 && b != 0 && c != 0 && a != b && b != c, "three sectors' sub-sectors");
        let planner = planner.starting_at(a);
        let into = |s: u16| *world.graph.get(s).unwrap();
        // 1.85 rounds to 2.
        assert_eq!(world.planner_edge_cost(&planner, a, &into(b)), 12, "along a row");
        assert_eq!(world.planner_edge_cost(&planner, a, &into(c)), 16, "across");
        assert_eq!(world.planner_edge_cost(&planner, b, &into(b)), 12, "inside a sector too");
    }

    /// The wall on a sub-sector's centre tile is found by its class alone (0042e814), so one
    /// replaced this tick is its owner's still, dead, until the tick's deletions.
    #[test]
    fn a_wall_replaced_this_tick_is_still_its_owner_s() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        fixture.players = 3;
        fixture.classes.resize(6, crate::classes::Class::default());
        fixture.classes[5] = fixture.classes[1];
        let mut sets = std::vec![[0u64; crate::effects::SET_WORDS]; 10];
        sets[crate::map::index(crate::repair_sites::WALL_SET.unsigned_abs())][0] |= 1 << 1 | 1 << 5;
        fixture.sets = sets;
        let mut world = fixture.world(1);
        world.ensure_sub_sectors();
        let mut wall = *world.graph.get(world.sub_sector_at((17, 17))).unwrap();
        (wall.kind, wall.center) = (kind::WALL, (17, 17));
        assert_eq!(world.blocker_on(&wall, kind::WALL), None, "nothing there");
        let old = world.spawn(2, 1, 17.5, 17.5, None).unwrap();
        assert_eq!(world.blocker_on(&wall, kind::WALL), Some(2), "player 2's");
        world.added.ticking = true;
        world.convert_units(2, 1, 5);
        assert!(world.index_of(old).is_none(), "rebuilt under a new id");
        assert_eq!(world.blocker_on(&wall, kind::WALL), Some(2), "the old one, dead");
        assert_eq!(world.blocker_on(&wall, kind::GATE), None, "no gate");
        world.flush_additions();
        assert_eq!(world.blocker_on(&wall, kind::WALL), Some(2), "the new one");
    }

    /// A step into a wall costs 750 more, the owner's own wall as much as an enemy's: the lookup
    /// of its owner reads a word that is always 0 (0042e7a9). The entry 3 weight scales it.
    #[test]
    fn a_wall_costs_the_same_whoever_owns_it() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        let mut world = fixture.world(1);
        world.ensure_sub_sectors();
        let mut weights = [1.0f32; WEIGHTS];
        let (a, b) = (world.sub_sector_at((10, 17)), world.sub_sector_at((17, 17)));
        let mut wall = *world.graph.get(b).unwrap();
        wall.kind = kind::WALL;
        for owner in [1, 2] {
            wall.key = owner;
            let planner = Planner::new(&weights, (1, Some(2)), (1, 1)).starting_at(a);
            assert_eq!(world.planner_edge_cost(&planner, a, &wall), 762, "owner {owner}");
        }
        weights[3] = 0.5;
        let planner = Planner::new(&weights, (1, Some(2)), (1, 1)).starting_at(a);
        assert_eq!(world.planner_edge_cost(&planner, a, &wall), 387, "scaled");
    }

    /// A sub-group whose last member goes keeps that member's mask: slot 98 (0045d911) and slot 76
    /// (0045ef65) run slot 96, and so slot 20, only while somebody is left. One that never had a
    /// member has the constructor's, every kind shut (00459556's `memset` of 0).
    #[test]
    fn an_emptied_sub_group_keeps_its_last_members_mask() {
        use crate::computer::groups::{Member, SubGroup};
        let mut fixture = crate::world::tests::Fixture::sized(16);
        let mut world = fixture.world(1);
        let mut sub = SubGroup::default();
        assert_eq!(mask(&world, &sub), [false; KINDS], "as made");
        let id = world.spawn(1, 1, 16.5, 16.5, None).unwrap();
        sub.members.push(Member { id, ..Member::default() });
        crate::computer::member_order::sort(&world, &mut sub);
        let held = mask(&world, &sub);
        assert!(held.contains(&false) && held.contains(&true), "a foot soldier's");
        sub.members.remove(0);
        crate::computer::member_order::sort_again(&world, &mut sub, 2);
        assert_eq!(mask(&world, &sub), held, "its last member's, with nobody left");
        renew_mask(&world, &mut sub);
        assert_eq!(mask(&world, &sub), [true; KINDS], "a rally's with nobody");
    }

    /// The helicopters' step (004149bc) with their zero weights: 10 along a sector row, 14
    /// across, the influence adding nothing.
    #[test]
    fn a_flying_step_costs_its_sectors_alone() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        let mut world = fixture.world(1);
        world.ensure_sub_sectors();
        let at = |x: u32, y: u32| world.sub_sector_at((x, y));
        let (a, b, c) = (at(10, 17), at(17, 17), at(17, 24));
        let planner = Planner::flying((1, Some(2))).starting_at(a);
        let into = |s: u16| *world.graph.get(s).unwrap();
        assert_eq!(world.planner_edge_cost(&planner, a, &into(b)), 10, "along a row");
        assert_eq!(world.planner_edge_cost(&planner, a, &into(c)), 14, "across");
    }

    /// The breach planner's step (0044695d): 10 along a sector row or column, 14 across, with
    /// no influence cost added, and twice that into a wall.
    #[test]
    fn a_breach_step_costs_ten_or_fourteen_alone() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        let mut world = fixture.world(1);
        world.ensure_sub_sectors();
        let weights = [1.0f32; WEIGHTS];
        let planner = Planner::breaching(&weights, (1, Some(2)), [true; KINDS]);
        let at = |world: &World<'_>, x: u32, y: u32| world.sub_sector_at((x, y));
        let (a, b, c) = (at(&world, 10, 17), at(&world, 17, 17), at(&world, 17, 24));
        let planner = planner.starting_at(a);
        let into = |s: u16| *world.graph.get(s).unwrap();
        assert_eq!(world.planner_edge_cost(&planner, a, &into(b)), 10, "along a row");
        assert_eq!(world.planner_edge_cost(&planner, a, &into(c)), 14, "across");
        let mut wall = into(b);
        wall.kind = kind::WALL;
        assert_eq!(world.planner_edge_cost(&planner, a, &wall), 20, "into a wall");
    }

    /// Slot 20 (004472a9, disassembled): each member's table is written over the mask's own
    /// record and ANDed with itself, so the first member's table stands, not the AND of all;
    /// walls and gates are set last.
    #[test]
    fn the_mask_is_the_first_member_s_table() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        let deep = usize::from(crate::map::TILE_CLASS_DEEP_WATER);
        fixture.classes[1].passes[deep] = false;
        fixture.classes[2] = fixture.classes[1];
        fixture.classes[2].passes[deep] = true;
        let mut world = fixture.world(1);
        let walker = world.spawn(1, 1, 16.5, 16.5, None).unwrap();
        let swimmer = world.spawn(1, 2, 17.5, 16.5, None).unwrap();
        let mut sub = SubGroup::crew(Head::EMPTY, 2);
        (sub.members[0].id, sub.members[1].id) = (swimmer, walker);
        let kinds = mask(&world, &sub);
        assert!(kinds[usize::from(kind::WATER)], "the swimmer's table, the first member's");
        (sub.members[0].id, sub.members[1].id) = (walker, swimmer);
        let kinds = mask(&world, &sub);
        assert!(!kinds[usize::from(kind::WATER)], "now the walker's");
        assert!(kinds[usize::from(kind::WALL)] && kinds[usize::from(kind::GATE)], "set last");
    }

    /// Who fits a helicopter counts in the route's weights until no air transport was to be had
    /// (`+0x248`, 0045656e); the mark survives a save's words.
    #[test]
    #[allow(clippy::large_stack_arrays, reason = "bounded lists, no allocation")]
    fn a_grounded_sub_group_counts_no_helicopter_fits() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].fits[HELICOPTER] = true;
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let mut sub = SubGroup::crew(Head::EMPTY, 1);
        sub.members[0].id = id;
        assert_eq!(tallies(&world, &sub).0, 1, "it fits one");
        assert_eq!(tallies(&world, &sub).3, 0.5f32 * BOLDNESS_SCALE, "boldness not yet drawn");
        sub.members[0].boldness = crate::computer::groups::Share::of(0.25);
        assert_eq!(tallies(&world, &sub).3, 0.25f32 * BOLDNESS_SCALE, "its own boldness");
        sub.grounded = true;
        assert_eq!(tallies(&world, &sub).0, 0, "none to be had");
        let mission = Some(crate::computer::groups::Mission::Attack);
        let group = crate::computer::groups::Group { mission, enemy: 2, ..Default::default() };
        let land = crate::computer::intelligence::LAND;
        world.groups.make((1, 0), group, &[(land, sub)]);
        let words: std::vec::Vec<u32> = world.groups.words(1, 0).collect();
        let mut words = words.into_iter();
        let room = world.groups.take_words((1, 1), &mut || words.next().ok_or(()), true);
        assert!(room.unwrap().is_some() && words.next().is_none(), "read back");
        assert!(world.groups.view((1, 1, land)).grounded, "kept by a save");
    }
}
